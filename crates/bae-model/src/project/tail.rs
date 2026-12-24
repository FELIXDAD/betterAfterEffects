//! Saving into a large project file by writing at its end only: a package
//! with gigabytes of footage is not copied for every save, which takes minutes
//! on a NAS.
//!
//! Nothing that is in the file is touched. A save adds, in this order:
//!
//! 1. the entries that are new or changed;
//! 2. [`Link`]: where the file ended before, and a check of what follows;
//! 3. the directory of all entries, and the zip's end record.
//!
//! The first is on disk before the rest is written. A power cut anywhere in
//! between leaves the directory of the save before where it was: [`open`]
//! finds it, and the next save cuts off what the interrupted one left. The
//! end record says that there is a [`Link`] by its comment, the project's ID
//! and a space (which readers without this trim): by how long it is, so that
//! one that is only partly there says it too.
//!
//! Zip programs read such a file like any other; one that an interrupted save
//! left, only this version does.
//!
//! One at a time saves ([`SavingLock`]), others go on reading: what they have
//! open stays where it is.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use zip::ZipArchive;
use zip::read::{ArchiveOffset, Config};
use zip::result::ZipError;

use super::container::{self, ID_MARK, Stamp};
use super::{ProjectError, inode_of, team_folder};

/// Smaller files are copied: that takes no time worth the difference.
static WORTH: AtomicU64 = AtomicU64::new(64 << 20);

/// Tests: files from `size` bytes on are written at their end, wherever they
/// are.
#[doc(hidden)]
pub fn write_at_end_from(size: u64) {
    WORTH.store(size, Ordering::Relaxed);
    ANYWHERE.store(true, Ordering::Relaxed);
}

static ANYWHERE: AtomicBool = AtomicBool::new(false);

/// (Tests.)
fn always() -> bool {
    #[cfg(test)]
    if tests::AT_END.get().is_some() {
        return true;
    }
    ANYWHERE.load(Ordering::Relaxed)
}

/// Whether a save of the file at `path`, `size` bytes long, writes at its end.
/// Not where the system makes a copy of it in no time (a clone, APFS).
pub(super) fn worth_it(path: &Path, size: u64) -> bool {
    #[cfg(test)]
    if let Some(always) = tests::AT_END.get() {
        return always;
    }
    size >= WORTH.load(Ordering::Relaxed) && (ANYWHERE.load(Ordering::Relaxed) || !clones(path))
}

#[cfg(target_os = "macos")]
fn clones(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return true;
    };
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: a NUL-terminated path and room for the answer, which is read
    // only if the call says it wrote it.
    let info = unsafe {
        if libc::statfs(name.as_ptr(), info.as_mut_ptr()) != 0 {
            return true;
        }
        info.assume_init()
    };
    let kind = info.f_fstypename.iter().map(|c| *c as u8);
    kind.take_while(|c| *c != 0).eq(*b"apfs")
}

#[cfg(not(target_os = "macos"))]
fn clones(_: &Path) -> bool {
    false
}

// ---- reading ----

/// A file up to where a save in it ended.
#[derive(Debug)]
pub struct Front {
    file: fs::File,
    at: u64,
    end: u64,
    /// The last [`Self::LAST`] bytes, once something there is read.
    last: Option<Vec<u8>>,
}

impl Front {
    /// The directory is there, and what the last saves added: read at once. A
    /// share answers each of many small reads after a delay.
    const LAST: u64 = 256 << 10;

    fn new(file: fs::File, end: u64) -> Self {
        // (A clone shares its place with the handle it is of.)
        let last = None;
        let at = 0;
        Front {
            file,
            at,
            end,
            last,
        }
    }
}

impl Read for Front {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_sub(self.at);
        let most = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let last = self.end.saturating_sub(Self::LAST);
        if self.at >= last && most > 0 {
            let bytes = match &mut self.last {
                Some(bytes) => bytes,
                none => none.insert(read_at(&self.file, last, (self.end - last) as usize)?),
            };
            let from = (self.at - last) as usize;
            buf[..most].copy_from_slice(&bytes[from..from + most]);
            self.at += most as u64;
            return Ok(most);
        }
        self.file.seek(SeekFrom::Start(self.at))?;
        let n = self.file.read(&mut buf[..most])?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Front {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.end.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// The zip of a project file.
pub type ProjectZip = ZipArchive<BufReader<Front>>;

/// `file`, any zip, read as a project's is: what reads a zip is in the executable once for
/// each kind of file it reads from.
pub fn open_zip(file: fs::File) -> Result<ProjectZip, ZipError> {
    let len = file.metadata()?.len();
    ZipArchive::new(BufReader::new(Front::new(file, len)))
}

/// The last whole save in a file.
#[derive(Debug)]
pub(super) struct Found {
    pub zip: ProjectZip,
    /// Where it ends.
    pub end: u64,
    /// Something follows: a save that was interrupted, or is going on.
    pub torn: bool,
}

/// The last whole save in `file`. `earlier`: where the file ended before the
/// save that may be going on, or was interrupted ([`SavingLock::ended`]).
/// `search` for it, too, if nothing says where: that may read all of the file.
pub(super) fn open(
    file: &fs::File,
    earlier: &dyn Fn() -> Option<u64>,
    search: bool,
) -> Result<Found, ZipError> {
    // Whoever saves may cut something off while this reads it.
    let mut tried = 0;
    loop {
        tried += 1;
        match open_once(file, earlier, search) {
            Err(ZipError::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof && tried < 3 => {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
}

fn open_once(
    file: &fs::File,
    earlier: &dyn Fn() -> Option<u64>,
    search: bool,
) -> Result<Found, ZipError> {
    let len = file.metadata()?.len();
    let last = end_record(file, len)?;
    if let Some(zip) = whole(file, len, last.as_ref())? {
        return Ok(Found {
            zip,
            end: len,
            torn: false,
        });
    }
    let linked = match &last {
        Some(last) => Link::read(file, last)?.map(|link| link.before),
        None => None,
    };
    let known = linked.into_iter().chain(std::iter::from_fn({
        let mut asked = false;
        move || (!std::mem::replace(&mut asked, true)).then(earlier)?
    }));
    for end in known.filter(|end| *end < len) {
        if let Some(zip) = whole(file, end, end_record(file, end)?.as_ref())? {
            return Ok(Found {
                zip,
                end,
                torn: true,
            });
        }
    }
    if search && let Some((zip, end)) = search_back(file, len)? {
        return Ok(Found {
            zip,
            end,
            torn: true,
        });
    }
    // Another program's: whatever a zip reader makes of it.
    Ok(Found {
        zip: open_zip(file.try_clone()?)?,
        end: len,
        torn: false,
    })
}

/// The save that ends at `end`, if it is all there. `last`: the end record
/// there.
fn whole(file: &fs::File, end: u64, last: Option<&End>) -> io::Result<Option<ProjectZip>> {
    let Some(last) = last else {
        return Ok(None);
    };
    if last.linked && !Link::read(file, last)?.is_some_and(|link| link.holds) {
        return Ok(None);
    }
    // Offsets count from the start of the file. In an archive that is footage
    // itself they do not: it is never taken for the project.
    let from_start = Config {
        archive_offset: ArchiveOffset::Known(0),
    };
    let front = BufReader::new(Front::new(file.try_clone()?, end));
    let zip = ZipArchive::with_config(from_start, front).ok();
    Ok(zip.filter(|zip| zip.central_directory_start() == last.directory))
}

fn read_at(file: &fs::File, at: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut file = file;
    let mut bytes = vec![0; len];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

const END: [u8; 4] = *b"PK\x05\x06";
const END_LEN: usize = 22;
const END64: [u8; 4] = *b"PK\x06\x06";
const END64_LEN: usize = 56;
const LOCATOR: [u8; 4] = *b"PK\x06\x07";
const LOCATOR_LEN: usize = 20;

/// The end record of a zip.
#[derive(Debug)]
struct End {
    /// Where its comment ends.
    end: u64,
    /// Where the directory starts.
    directory: u64,
    /// There is a [`Link`] before the directory.
    linked: bool,
}

/// The end record that `end` is the end of. Only with a comment as short as
/// ours, or none.
fn end_record(file: &fs::File, end: u64) -> io::Result<Option<End>> {
    const MOST: usize = END_LEN + 64;
    let len = MOST.min(usize::try_from(end).unwrap_or(MOST));
    let bytes = read_at(file, end - len as u64, len)?;
    for at in (0..=len.saturating_sub(END_LEN)).rev() {
        if len < END_LEN || !bytes[at..].starts_with(&END) {
            continue;
        }
        let comment = &bytes[at + END_LEN..];
        if usize::from(u16_at(&bytes, at + 20)) != comment.len() {
            continue;
        }
        let mut directory = u64::from(u32_at(&bytes, at + 16));
        if directory == u64::from(u32::MAX) {
            let Some(start) = (end - (len - at) as u64).checked_sub(LOCATOR_LEN as u64) else {
                continue;
            };
            let locator = read_at(file, start, LOCATOR_LEN)?;
            let end64 = u64_at(&locator, 8);
            if !locator.starts_with(&LOCATOR) || end64.saturating_add(END64_LEN as u64) > start {
                continue;
            }
            let end64 = read_at(file, end64, END64_LEN)?;
            if !end64.starts_with(&END64) {
                continue;
            }
            directory = u64_at(&end64, 48);
        }
        if directory > end {
            continue;
        }
        return Ok(Some(End {
            end,
            directory,
            linked: comment.len() == LINKED_COMMENT,
        }));
    }
    Ok(None)
}

/// Right before the directory a save at the end of the file wrote.
#[derive(Debug)]
struct Link {
    /// Where the file ended before: the end of the save before.
    before: u64,
    /// What follows is what was written.
    holds: bool,
}

impl Link {
    const MARK: [u8; 8] = *b"BAEprev1";
    const LEN: usize = 32;

    /// `rest`: the directory and the end record.
    fn bytes(before: u64, rest: &[u8]) -> Vec<u8> {
        let mut link = Self::MARK.to_vec();
        link.extend(before.to_le_bytes());
        link.extend(&Self::check(before, rest)[..16]);
        link
    }

    fn check(before: u64, rest: &[u8]) -> [u8; 32] {
        let mut check = blake3::Hasher::new();
        check.update(&before.to_le_bytes());
        check.update(rest);
        *check.finalize().as_bytes()
    }

    fn read(file: &fs::File, last: &End) -> io::Result<Option<Self>> {
        let start = last.directory.checked_sub(Self::LEN as u64);
        let Some(start) = start.filter(|_| last.linked) else {
            return Ok(None);
        };
        let Ok(len) = usize::try_from(last.end - start) else {
            return Ok(None);
        };
        let bytes = read_at(file, start, len)?;
        if !bytes.starts_with(&Self::MARK) {
            return Ok(None);
        }
        let before = u64_at(&bytes, 8);
        let rest = &bytes[Self::LEN..];
        Ok(Some(Link {
            before,
            holds: bytes[16..32] == Self::check(before, rest)[..16],
        }))
    }
}

/// The last whole save that ends before `len`, wherever: for a file that was
/// moved without what says where it ended.
fn search_back(file: &fs::File, len: u64) -> io::Result<Option<(ProjectZip, u64)>> {
    const STEP: u64 = 1 << 20;
    let mut end = len;
    while end > 0 {
        let start = end.saturating_sub(STEP);
        // (With what a record cut in two by `end` needs.)
        let most = (END_LEN as u64 - 1).min(len - end);
        let bytes = read_at(file, start, (end - start + most) as usize)?;
        for at in (0..bytes.len().saturating_sub(END_LEN - 1)).rev() {
            if !bytes[at..].starts_with(&END) || at as u64 >= end - start {
                continue;
            }
            let comment = u64::from(u16_at(&bytes, at + 20));
            let ends = start + at as u64 + END_LEN as u64 + comment;
            if ends < len
                && let Some(zip) = whole(file, ends, end_record(file, ends)?.as_ref())?
            {
                return Ok(Some((zip, ends)));
            }
        }
        end = start;
    }
    Ok(None)
}

// ---- one at a time ----

/// Whoever holds it is the only one who writes into a project's file, or puts
/// a new one in its place: a lock in the hidden folder next to it
/// ([`team_folder`]), not on the file, which others go on reading. Not
/// everybody has one: earlier versions put a new file in the place of the old
/// one, which is noticed ([`AtEnd::write`]).
///
/// A share may give the same lock to several computers. So it is not enough:
/// whoever has it makes a note next to it, and a file is only ever made by one.
#[derive(Debug)]
pub struct SavingLock {
    file: Option<fs::File>,
    lock: PathBuf,
    note: PathBuf,
    /// In the note: whose it is.
    id: String,
    /// The folder was made for it.
    folder: Option<PathBuf>,
}

impl SavingLock {
    const LOCK: &str = "saving.lock";
    /// Where the file ended before the save that is going on, and its
    /// [`id`](Self::id): always as long.
    const NOTE: &str = "saving";
    const ATTRIBUTES: &str = "._";

    /// Takes it for the project file at `project`. Waits as long as somebody
    /// else gets on with a save. `None`: locks do not work there, the other
    /// one is stuck, or `cancel`.
    pub fn take(project: &Path, cancel: Option<&AtomicBool>) -> Option<Self> {
        const STUCK: Duration = Duration::from_secs(15);
        #[cfg(test)]
        if tests::EARLIER_VERSION.get() {
            return None;
        }
        let folder = team_folder(project);
        let made = fs::create_dir(&folder).is_ok();
        if made {
            super::hide_folder(&folder);
        }
        let mut lock = SavingLock {
            file: None,
            lock: folder.join(Self::LOCK),
            note: folder.join(Self::NOTE),
            id: container::new_id(),
            folder: made.then_some(folder),
        };
        let mut theirs = Progress::new(project);
        let mut not_there = 0;
        loop {
            let opened = fs::File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock.lock);
            match opened.as_ref().map(try_lock) {
                // macOS says this instead of "somebody has it" where that is a
                // Windows computer. The note keeps the two apart all the same.
                Ok(done) if !matches!(done, Err(fs::TryLockError::WouldBlock)) => {
                    if let Err(e) = done {
                        no_lock(&e);
                    }
                    let file = opened.expect("just locked");
                    // The one there is the one locked: whoever had it before
                    // may have removed it.
                    if is_at(&file, &lock.lock) {
                        lock.file = Some(file);
                        match lock.make_note(project, cancel) {
                            Made::Yes => {}
                            Made::FolderGone => continue,
                            Made::No => return None,
                        }
                        if lock.folder.is_none() {
                            // Left by one that did not get to remove it.
                            let folder = team_folder(project);
                            lock.folder = Self::nobody_edits(&folder).then_some(folder);
                        }
                        return Some(lock);
                    }
                    not_there += 1;
                    if not_there > 5 {
                        return None;
                    }
                }
                Ok(_) => {}
                // (Windows: being deleted.)
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
                // The folder went with the last one who had the project open.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let folder = team_folder(project);
                    match fs::create_dir(&folder) {
                        Ok(()) => {
                            super::hide_folder(&folder);
                            lock.folder = Some(folder);
                            continue;
                        }
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        // Nothing can be written there.
                        Err(_) => return None,
                    }
                }
                Err(_) => return None,
            }
            let still = theirs.stands_still();
            if still > STUCK || cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return None;
            }
            std::thread::sleep(TURN);
        }
    }

    /// Makes the note, once nobody else has one there. One that an interrupted
    /// save left is taken over when nothing happened for a while.
    fn make_note(&self, project: &Path, cancel: Option<&AtomicBool>) -> Made {
        let mut theirs = Progress::new(project);
        let mut seen = None;
        loop {
            let made = fs::File::options()
                .write(true)
                .create_new(true)
                .open(&self.note)
                .and_then(|mut note| note.write_all(self.line(None).as_bytes()));
            match made {
                Ok(()) => return Made::Yes,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                // (Windows: being deleted.)
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Made::FolderGone,
                Err(_) => return Made::No,
            }
            #[cfg(test)]
            if tests::KEPT_OUT_BY.get() == tests::KeptOutBy::Nothing {
                return Made::Yes;
            }
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Made::No;
            }
            let note = read_note(&self.note);
            if seen.as_ref() != Some(&note) {
                seen = Some(note);
                theirs = Progress::new(project);
            } else if theirs.stands_still() >= left_after() {
                // Several may do this at once: the last one to write has it.
                let line = self.line(Self::ended(project));
                let written = fs::File::options()
                    .write(true)
                    .open(&self.note)
                    .and_then(|mut note| note.write_all(line.as_bytes()));
                match written {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Made::No,
                    _ => {}
                }
                std::thread::sleep(left_after() / 10);
                if self.is_ours() {
                    return Made::Yes;
                }
                seen = None;
            }
            std::thread::sleep(TURN);
        }
    }

    fn line(&self, end: Option<u64>) -> String {
        let end = end.map_or_else(|| "-".to_owned(), |end| end.to_string());
        format!("{end:0>20} {}\n", self.id)
    }

    /// The note is the one we made: nobody took it over.
    pub(super) fn is_ours(&self) -> bool {
        read_note(&self.note).is_some_and(|line| line.split_whitespace().nth(1) == Some(&self.id))
    }

    /// Nothing of BAE's but the lock is in the folder: nobody edits the
    /// project. Systems and file servers leave things of their own there.
    fn nobody_edits(folder: &Path) -> bool {
        fs::read_dir(folder).is_ok_and(|entries| {
            entries.into_iter().all(|e| {
                e.is_ok_and(|e| {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    // (Attributes of a file on macOS, `._saving`; one deleted
                    // while it was open there, `.smbdelete…`.)
                    let hidden = name.starts_with('.');
                    let systems = ["@eaDir", "Thumbs.db", "desktop.ini"];
                    hidden
                        || [Self::LOCK, Self::NOTE].contains(&&*name)
                        || systems.contains(&&*name)
                })
            })
        })
    }

    /// Removes what is in the folder of nobody's: attributes of the lock and the
    /// note, and files that were open on a Mac when they were deleted.
    fn remove_left(folder: &Path) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let of = name.strip_prefix(Self::ATTRIBUTES);
            if of.is_some_and(|of| [Self::LOCK, Self::NOTE].contains(&of))
                || name.starts_with(".smbdelete")
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Where the file at `project` ended before a save that is going on, or
    /// was interrupted.
    pub(super) fn ended(project: &Path) -> Option<u64> {
        let note = read_note(&team_folder(project).join(Self::NOTE))?;
        note.split_whitespace().next()?.parse().ok()
    }

    /// Somebody is saving into the file at `project` right now.
    pub fn is_held(project: &Path) -> bool {
        if Self::ended(project).is_none() {
            return false;
        }
        let lock = fs::File::options()
            .write(true)
            .open(team_folder(project).join(Self::LOCK));
        // (An error: see `take`.)
        matches!(lock.map(|lock| try_lock(&lock)), Ok(Err(_)))
    }

    /// The save that begins now goes from `end` on. (Not synced: if a power cut
    /// takes it, where the save before ended is searched for.)
    fn note(&self, end: u64) -> io::Result<()> {
        let mut note = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.note)?;
        note.write_all(self.line(Some(end)).as_bytes())
    }
}

/// Between two looks whether it is our turn.
const TURN: Duration = Duration::from_millis(20);

/// What [`SavingLock::make_note`] did.
enum Made {
    Yes,
    /// It went with the last one who had the project open.
    FolderGone,
    No,
}

fn read_note(note: &Path) -> Option<String> {
    let mut line = String::new();
    let mut file = crate::durable::open_uncached(note).ok()?;
    file.read_to_string(&mut line).ok()?;
    Some(line)
}

/// How long nothing happens to the file and the note before the save is taken
/// for an interrupted one. (Where the lock works, nobody else gets that far.)
fn left_after() -> Duration {
    #[cfg(test)]
    if let Some(after) = tests::LEFT_AFTER.get() {
        return after;
    }
    Duration::from_secs(5)
}

fn try_lock(file: &fs::File) -> Result<(), fs::TryLockError> {
    #[cfg(test)]
    match tests::KEPT_OUT_BY.get() {
        tests::KeptOutBy::Lock => {}
        tests::KeptOutBy::NoteWithoutLocks => {
            return Err(fs::TryLockError::Error(io::ErrorKind::Unsupported.into()));
        }
        _ => return Ok(()),
    }
    file.try_lock()
}

fn no_lock(error: &fs::TryLockError) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::info!("no lock while saving ({error}): the note next to it does");
    }
}

/// Whether somebody else gets on with a save of the project at `project`.
struct Progress<'a> {
    project: &'a Path,
    len: Option<u64>,
    /// Of the new file it writes to take the project's place.
    new: u64,
    since: Instant,
    looked: Instant,
}

impl<'a> Progress<'a> {
    fn new(project: &'a Path) -> Self {
        let now = Instant::now();
        Progress {
            project,
            len: len_now(project).ok(),
            new: 0,
            since: now,
            looked: now,
        }
    }

    /// How long nothing has happened.
    fn stands_still(&mut self) -> Duration {
        const LOOK: Duration = Duration::from_secs(1);
        let len = len_now(self.project).ok();
        let mut new = self.new;
        if self.looked.elapsed() >= LOOK {
            new = super::temps(self.project)
                .iter()
                .filter_map(|path| len_now(path).ok())
                .sum();
            self.looked = Instant::now();
        }
        if (len, new) != (self.len, self.new) {
            (self.len, self.new, self.since) = (len, new, Instant::now());
        }
        self.since.elapsed()
    }
}

/// How long the file at `path` is on its disk or share.
fn len_now(path: &Path) -> io::Result<u64> {
    Ok(crate::durable::open_uncached(path)?.metadata()?.len())
}

impl Drop for SavingLock {
    fn drop(&mut self) {
        if self.is_ours() {
            let _ = fs::remove_file(&self.note);
        }
        let Some(folder) = &self.folder else {
            return;
        };
        if cfg!(windows) {
            // Not while it is open; whoever gets it meanwhile keeps it.
            self.file = None;
        }
        let _ = fs::remove_file(&self.lock);
        self.file = None;
        // Unless somebody opened the project meanwhile. On a share the lock may
        // be there a moment longer, or what the system made of it.
        for wait in [5, 10, 20, 40, 80, 160, 320, 320] {
            match fs::remove_dir(folder) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {}
                _ => return,
            }
            if !Self::nobody_edits(folder) || self.note.exists() {
                return;
            }
            Self::remove_left(folder);
            std::thread::sleep(Duration::from_millis(wait));
        }
        // A file server keeps what was open when it was deleted for longer.
        let folder = folder.clone();
        let later = move || {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_secs(1));
                Self::remove_left(&folder);
                if fs::remove_dir(&folder).is_ok() || !Self::nobody_edits(&folder) {
                    return;
                }
            }
        };
        let _ = std::thread::Builder::new()
            .name("bae-folder-left".into())
            .spawn(later);
    }
}

fn is_at(file: &fs::File, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let own = file.metadata().map(|m| (m.dev(), m.ino()));
        own.ok().is_some_and(|own| inode_of(path) == Some(own))
    }
    #[cfg(not(unix))]
    {
        // An open file cannot be replaced there.
        let _ = (file, inode_of(path));
        path.exists()
    }
}

// ---- writing ----

/// A save about to be written at the end of the project's file.
#[derive(Debug)]
pub(super) struct AtEnd<'a> {
    path: PathBuf,
    file: fs::File,
    /// Where the save before ends.
    before: u64,
    lock: &'a SavingLock,
}

/// What [`AtEnd::begin`] found.
pub(super) enum Begun<'a> {
    Here(AtEnd<'a>),
    /// The file is to be written as a whole.
    Whole,
    /// Somebody saved it since it was looked at.
    Changed,
}

/// Files another one could not take the place of, and when: writing all of a
/// large one for nothing takes long.
static KEPT_IN_PLACE: Mutex<BTreeMap<PathBuf, Instant>> = Mutex::new(BTreeMap::new());

/// Somebody kept the file at `path` open a while ago ([`note_kept_in_place`]).
pub(super) fn is_kept_in_place(path: &Path) -> bool {
    const FOR: Duration = Duration::from_secs(600);
    let mut all = KEPT_IN_PLACE.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, at| at.elapsed() < FOR);
    all.contains_key(path)
}

pub(super) fn note_kept_in_place(path: &Path) {
    let mut all = KEPT_IN_PLACE.lock().unwrap_or_else(|e| e.into_inner());
    all.insert(path.to_owned(), Instant::now());
}

/// The lock to save into the file at `path`, if that is done at its end.
/// Taken before what others saved is read: then nobody comes in between.
pub(super) fn lock_to_save(path: &Path, cancel: Option<&AtomicBool>) -> Option<SavingLock> {
    let len = fs::metadata(path).ok()?.len();
    worth_it(path, len).then(|| SavingLock::take(path, cancel))?
}

impl<'a> AtEnd<'a> {
    /// `seen`: the file at `path` when what others saved was read.
    ///
    /// Not where most of the file is the project itself, which every save adds
    /// again. And (`tidy`) not once more than a quarter of it is waste, unless
    /// somebody has the project open: written as a whole it is without, which
    /// takes minutes on a share. Whoever closes the project last does it then
    /// ([`container::tidy`]). It goes on at its end if the new one cannot take
    /// its place.
    pub fn begin(
        path: &Path,
        id: &str,
        seen: Stamp,
        tidy: bool,
        lock: &'a SavingLock,
    ) -> io::Result<Begun<'a>> {
        if id.len() != ID_LEN {
            return Ok(Begun::Whole);
        }
        // (By a version that does not know the lock.)
        if container::stamp(path) != seen {
            return Ok(Begun::Changed);
        }
        let file = match fs::File::options().read(true).write(true).open(path) {
            Ok(file) => file,
            // Somebody keeps others from writing: a new file does not mind.
            Err(e) if container::in_use(&e) => return Ok(Begun::Whole),
            Err(e) => return Err(e),
        };
        // One that cannot be read fails the save as ever, where it is read.
        let Ok(found) = open(&file, &|| SavingLock::ended(path), true) else {
            return Ok(Begun::Whole);
        };
        let share = container::share(&found.zip).unwrap_or_default();
        let tidy = tidy && lock.folder.is_some() && share.waste > share.used / 4;
        if share.files < share.used / 2 && !always() || tidy {
            return Ok(Begun::Whole);
        }
        // The others know from here on. Whoever got in all the same, before
        // that, is in the file by now.
        if lock.note(found.end).is_err() {
            return Ok(Begun::Whole);
        }
        #[cfg(test)]
        tests::now(tests::When::Noted);
        if len_now(path).ok() != seen.map(|(len, _)| len) {
            return Ok(Begun::Changed);
        }
        // What an interrupted save left, first of all.
        if found.torn {
            tracing::warn!("{}: cutting off an unfinished save", path.display());
            cut(&file, found.end)?;
            settle(&file)?;
        }
        Ok(Begun::Here(AtEnd {
            path: path.to_owned(),
            file,
            before: found.end,
            lock,
        }))
    }

    /// Writes the save: the entries of the file that do not `go`, and those
    /// `put` adds. `None`: somebody put another file in its place meanwhile, or
    /// wrote into it; this one is in nobody's way, and to be done again.
    ///
    /// If it fails or is stopped, the file is as it was; with what somebody
    /// else saved, if they went on in our place.
    pub fn write(
        self,
        id: &str,
        goes: &dyn Fn(&[u8]) -> bool,
        put: impl FnOnce(&mut zip::ZipWriter<Tail<'_>>) -> Result<(), ProjectError>,
    ) -> Result<Option<Stamp>, ProjectError> {
        let written = self.write_rest(id, goes, put);
        // (Whoever went on in our place cut off what we left.)
        if written.is_err() && self.lock.is_ours() {
            let _ = cut(&self.file, self.before);
            let _ = settle(&self.file);
        }
        let Some((end, last)) = written.map_err(|e| e.of(&self.path))? else {
            return Ok(None);
        };
        #[cfg(test)]
        tests::now(tests::When::Written);
        let len = end + last.len() as u64;
        // As it is on the share, not in this computer's memory: what somebody
        // wrote at the same time, whom the lock did not keep out, may be over it.
        let is_there = crate::durable::open_uncached(&self.path)
            .is_ok_and(|file| read_at(&file, end, last.len()).is_ok_and(|there| there == last));
        if !is_there || !self.holds() {
            self.leave_theirs();
            return Ok(None);
        }
        drop(self.file);
        let now = container::stamp(&self.path);
        let ours = now.is_some_and(|(now, _)| now == len);
        Ok(ours.then_some(now))
    }

    /// The file ends with a whole save, and everything that was added since
    /// this one began is right.
    fn holds(&self) -> bool {
        let holds = || -> Result<bool, ZipError> {
            let file = crate::durable::open_uncached(&self.path)?;
            let len = file.metadata()?.len();
            let last = end_record(&file, len)?;
            let Some(mut zip) = whole(&file, len, last.as_ref())? else {
                return Ok(false);
            };
            let mut buffer = vec![0; 1 << 20];
            for i in 0..zip.len() {
                if zip.by_index_data(i)?.header_start() >= self.before {
                    // To its end: that compares the checksum.
                    let mut entry = zip.by_index(i)?;
                    while entry.read(&mut buffer)? > 0 {}
                }
            }
            Ok(true)
        };
        holds().unwrap_or(false)
    }

    /// Somebody else wrote into the file at the same time. What they saved
    /// stays once it is whole. Where both are mixed up neither is: they find
    /// out as we did, and the file goes back to the save before.
    fn leave_theirs(&self) {
        tracing::warn!("{}: somebody else saved into it", self.path.display());
        for _ in 0..10 {
            if !is_at(&self.file, &self.path) || self.holds() {
                return;
            }
            std::thread::sleep(left_after() / 25);
        }
        let _ = cut(&self.file, self.before);
        let _ = settle(&self.file);
    }

    /// Where the entries end, and what was written after them. `None`: we took
    /// so long that somebody else went on in our place.
    fn write_rest(
        &self,
        id: &str,
        goes: &dyn Fn(&[u8]) -> bool,
        put: impl FnOnce(&mut zip::ZipWriter<Tail<'_>>) -> Result<(), ProjectError>,
    ) -> Result<Option<(u64, Vec<u8>)>, ProjectError> {
        let there = end_record(&self.file, self.before)
            .map_err(ZipError::Io)?
            .ok_or_else(|| ProjectError::Zip("no directory".into()))?;
        let directory = read_at(
            &self.file,
            there.directory,
            (self.before - there.directory) as usize,
        )
        .map_err(ZipError::Io)?;
        let mut records: Vec<Vec<u8>> = Vec::new();
        for record in Records(&directory) {
            if !goes(name_of(record)) {
                records.push(record.to_vec());
            }
        }

        // The entries, as an archive of their own that starts at the end of
        // the file; its directory is only kept in memory.
        let file = self.file.try_clone().map_err(ZipError::Io)?;
        let tail = Tail::new(file, self.before, self.lock);
        let mut zip = zip::ZipWriter::new(tail.clone());
        let written = put(&mut zip).and_then(|()| {
            // An entry is finished when the next one begins.
            let plain = zip::write::SimpleFileOptions::default();
            zip.start_file("end", plain)?;
            Ok(zip.abort_file()?)
        });
        if !tail.goes_on() {
            return Ok(None);
        }
        written?;
        tail.hold();
        zip.finish()?;
        let (entries, own) = tail.held();
        for record in Records(&own) {
            records.push(moved(record, self.before));
        }

        let end = self.before + entries;
        cut(&self.file, end).map_err(ZipError::Io)?;
        // They are on disk before anything says that they are there.
        settle(&self.file).map_err(ZipError::Io)?;
        if !self.lock.is_ours() {
            return Ok(None);
        }
        let mut rest = records.concat();
        let directory = end + Link::LEN as u64;
        let len = rest.len() as u64;
        rest.extend(end_bytes(directory, len, records.len() as u64, id));
        let mut last = Link::bytes(self.before, &rest);
        last.extend(rest);
        write_at(&self.file, end, &last).map_err(ZipError::Io)?;
        settle(&self.file).map_err(ZipError::Io)?;
        Ok(Some((end, last)))
    }
}

// What is done to the file goes through these three.

fn write_at(file: &fs::File, at: u64, bytes: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    tests::note(|| tests::Step::Write(at, bytes.to_vec()));
    let mut file = file;
    file.seek(SeekFrom::Start(at))?;
    file.write_all(bytes)
}

fn cut(file: &fs::File, len: u64) -> io::Result<()> {
    #[cfg(test)]
    tests::note(|| tests::Step::Cut(len));
    file.set_len(len)
}

fn settle(file: &fs::File) -> io::Result<()> {
    #[cfg(test)]
    tests::note(|| tests::Step::Settle);
    crate::durable::sync_file(file)
}

/// The end of a file, written like a file of its own.
#[derive(Clone, Debug)]
pub(super) struct Tail<'a>(Rc<RefCell<TailState<'a>>>);

#[derive(Debug)]
struct TailState<'a> {
    file: fs::File,
    lock: &'a SavingLock,
    /// When the lock was known to be ours. By the clock: that of an [`Instant`]
    /// stands still while the computer sleeps.
    ours: SystemTime,
    /// Somebody else went on in our place.
    lost: bool,
    start: u64,
    at: u64,
    end: u64,
    /// From `end` on, what is written is kept here.
    held: Option<Vec<u8>>,
}

impl TailState<'_> {
    /// Nobody took over. Whoever did, after the share did not answer or the
    /// computer slept, has written where we would go on. Asked after every
    /// pause long before somebody does.
    fn goes_on(&mut self) -> bool {
        let pause = self.ours.elapsed();
        if !self.lost && pause.map_or(true, |pause| pause >= left_after() / 5) {
            self.lost = !self.lock.is_ours();
            self.ours = SystemTime::now();
        }
        !self.lost
    }
}

impl<'a> Tail<'a> {
    fn new(file: fs::File, start: u64, lock: &'a SavingLock) -> Self {
        Tail(Rc::new(RefCell::new(TailState {
            file,
            lock,
            ours: SystemTime::UNIX_EPOCH,
            lost: false,
            start,
            at: 0,
            end: 0,
            held: None,
        })))
    }

    fn goes_on(&self) -> bool {
        self.0.borrow_mut().goes_on()
    }

    /// The entries end where the writer is.
    fn hold(&self) {
        let mut tail = self.0.borrow_mut();
        tail.end = tail.at;
        tail.held = Some(Vec::new());
    }

    /// Where the entries end, and what was written after them.
    fn held(&self) -> (u64, Vec<u8>) {
        let mut tail = self.0.borrow_mut();
        (tail.end, tail.held.take().unwrap_or_default())
    }
}

impl Write for Tail<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let tail = &mut *self.0.borrow_mut();
        if let Some(held) = &mut tail.held {
            let at = tail
                .at
                .checked_sub(tail.end)
                .and_then(|at| usize::try_from(at).ok())
                .ok_or_else(|| io::Error::other("an entry that is finished"))?;
            held.resize(held.len().max(at + buf.len()), 0);
            held[at..at + buf.len()].copy_from_slice(buf);
        } else {
            let written = match tail.goes_on() {
                true => write_at(&tail.file, tail.start + tail.at, buf),
                false => Err(io::Error::other("somebody else saves into it")),
            };
            if let Err(e) = written {
                // What failed may have been a header further in front.
                tail.at = tail.end;
                return Err(e);
            }
            tail.end = tail.end.max(tail.at + buf.len() as u64);
        }
        tail.at += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Tail<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let tail = &mut *self.0.borrow_mut();
        let end = tail.end + tail.held.as_ref().map_or(0, |held| held.len() as u64);
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => end.checked_add_signed(by),
            SeekFrom::Current(by) => tail.at.checked_add_signed(by),
        };
        tail.at = at.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(tail.at)
    }
}

/// Hex digits of a project's ID.
const ID_LEN: usize = 32;
const LINKED_COMMENT: usize = ID_MARK.len() + ID_LEN + 1;

const RECORD: [u8; 4] = *b"PK\x01\x02";
const RECORD_LEN: usize = 46;

/// The records of a directory: up to the end record.
struct Records<'a>(&'a [u8]);

impl<'a> Iterator for Records<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.0.len() < RECORD_LEN || !self.0.starts_with(&RECORD) {
            return None;
        }
        let part = |at| usize::from(u16_at(self.0, at));
        let len = RECORD_LEN + part(28) + part(30) + part(32);
        let (record, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(record)
    }
}

fn name_of(record: &[u8]) -> &[u8] {
    &record[RECORD_LEN..RECORD_LEN + usize::from(u16_at(record, 28))]
}

/// `record` of an entry that is `by` bytes further on.
fn moved(record: &[u8], by: u64) -> Vec<u8> {
    const ZIP64: u16 = 1;
    const NOT_HERE: u32 = u32::MAX;
    let name = RECORD_LEN + usize::from(u16_at(record, 28));
    let extra = &record[name..name + usize::from(u16_at(record, 30))];
    let comment = &record[name + extra.len()..];
    // The sizes and the place, where they do not fit into the record itself.
    let (mut large, mut others) = (&[][..], Vec::<u8>::new());
    let mut rest = extra;
    while rest.len() >= 4 {
        let len = (4 + usize::from(u16_at(rest, 2))).min(rest.len());
        let (field, next) = rest.split_at(len);
        if u16_at(field, 0) == ZIP64 {
            large = &field[4..];
        } else {
            others.extend(field);
        }
        rest = next;
    }
    let mut value = |at: usize| {
        let small = u32_at(record, at);
        if small != NOT_HERE || large.len() < 8 {
            return u64::from(small);
        }
        let value = u64_at(large, 0);
        large = &large[8..];
        value
    };
    let sizes = [value(24), value(20)];
    let place = value(42) + by;

    let mut out = record[..name].to_vec();
    let mut large = Vec::new();
    for (at, value) in [(24, sizes[0]), (20, sizes[1]), (42, place)] {
        let small = u32::try_from(value).unwrap_or(NOT_HERE);
        if small == NOT_HERE {
            large.extend(value.to_le_bytes());
        }
        out[at..at + 4].copy_from_slice(&small.to_le_bytes());
    }
    let mut extra = Vec::new();
    if !large.is_empty() {
        extra.extend(ZIP64.to_le_bytes());
        extra.extend((large.len() as u16).to_le_bytes());
        extra.extend(large);
        // The version that reads it: 4.5.
        let needed = u16_at(record, 6).max(45);
        out[6..8].copy_from_slice(&needed.to_le_bytes());
    }
    extra.extend(others);
    out[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
    out.extend(extra);
    out.extend(comment);
    out
}

/// The end record for a directory of `count` records at `at`, `len` bytes
/// long, of the project `id`.
fn end_bytes(at: u64, len: u64, count: u64, id: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let small = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    let few = u16::try_from(count).unwrap_or(u16::MAX);
    if small(at) == u32::MAX || small(len) == u32::MAX || few == u16::MAX {
        let end64 = at + len;
        out.extend(END64);
        out.extend((END64_LEN as u64 - 12).to_le_bytes());
        out.extend(45_u16.to_le_bytes());
        out.extend(45_u16.to_le_bytes());
        out.extend([0; 8]);
        for value in [count, count, len, at] {
            out.extend(value.to_le_bytes());
        }
        out.extend(LOCATOR);
        out.extend([0; 4]);
        out.extend(end64.to_le_bytes());
        out.extend(1_u32.to_le_bytes());
        // Only the one above counts then.
        out.extend(END);
        out.extend([0; 4]);
        out.extend(few.to_le_bytes());
        out.extend(few.to_le_bytes());
        out.extend(small(len).to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
    } else {
        out.extend(END);
        out.extend([0; 4]);
        out.extend(few.to_le_bytes());
        out.extend(few.to_le_bytes());
        out.extend(small(len).to_le_bytes());
        out.extend(small(at).to_le_bytes());
    }
    let comment = format!("{ID_MARK}{id} ");
    out.extend((comment.len() as u16).to_le_bytes());
    out.extend(comment.into_bytes());
    out
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::super::*;
    use super::*;
    use crate::{AuthorId, CommandRegistry};

    /// What was done to the file.
    #[derive(Clone, Debug)]
    pub(super) enum Step {
        Write(u64, Vec<u8>),
        Cut(u64),
        /// What was done before is on disk.
        Settle,
    }

    thread_local! {
        /// Saves on this thread are written at the end of the file, or not.
        pub(super) static AT_END: Cell<Option<bool>> = const { Cell::new(None) };
        static STEPS: RefCell<Option<Vec<Step>>> = const { RefCell::new(None) };
        /// This thread does not know of the lock.
        pub(super) static EARLIER_VERSION: Cell<bool> = const { Cell::new(false) };
        /// Done once, at that point of a save.
        static MEANWHILE: RefCell<Option<Meanwhile>> = const { RefCell::new(None) };
        /// What keeps others on this thread from saving at the same time.
        pub(super) static KEPT_OUT_BY: Cell<KeptOutBy> = const { Cell::new(KeptOutBy::Lock) };
        pub(super) static LEFT_AFTER: Cell<Option<Duration>> = const { Cell::new(None) };
        /// Somebody has the file open: another cannot take its place.
        pub(in crate::project) static READ_BY_OTHERS: Cell<bool> = const { Cell::new(false) };
    }

    type Meanwhile = (When, Box<dyn FnOnce()>);

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) enum When {
        /// The others know that it begins.
        Noted,
        /// The entries are about to be settled.
        Settle,
        /// It is all written, and to be read again.
        Written,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) enum KeptOutBy {
        Lock,
        /// Everybody gets the lock.
        Note,
        /// The lock is an error (macOS, while a Windows computer has it).
        NoteWithoutLocks,
        Nothing,
    }

    fn meanwhile(when: When, done: impl FnOnce() + 'static) {
        MEANWHILE.set(Some((when, Box::new(done))));
    }

    pub(super) fn now(when: When) {
        let due = MEANWHILE.with_borrow_mut(|m| m.take_if(|(at, _)| *at == when));
        if let Some((_, done)) = due {
            done();
        }
    }

    pub(super) fn note(step: impl FnOnce() -> Step) {
        let step = step();
        if matches!(step, Step::Settle) {
            now(When::Settle);
        }
        STEPS.with_borrow_mut(|steps| {
            if let Some(steps) = steps {
                steps.push(step);
            }
        });
    }

    fn make(project: &mut Project, path: &str) {
        CommandRegistry::with_builtins()
            .execute(
                &mut project.stage,
                &AuthorId::new("user:test").unwrap(),
                "prim.create",
                json!({ "path": path, "prim_type": "Comp" }),
            )
            .unwrap();
    }

    fn has(project: &Project, path: &str) -> bool {
        project.stage.has_prim(&crate::PrimPath::new(path).unwrap())
    }

    /// Bytes that do not compress and differ by `seed`.
    fn noise(seed: u64, len: usize) -> Vec<u8> {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    /// `n` below `below`.
    fn pick(seed: &mut u64, below: usize) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % below.max(1) as u64) as usize
    }

    struct Desk {
        dir: tempfile::TempDir,
        path: PathBuf,
        project: Project,
    }

    impl Desk {
        /// A project with footage in it, saved once; from here on saves on this
        /// thread are written at its end.
        fn new() -> Self {
            AT_END.set(Some(true));
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Film.baez");
            let mut desk = Desk {
                project: Project::new(),
                dir,
                path,
            };
            make(&mut desk.project, "/A");
            let plate = desk.footage("plate.mov", &noise(1, 30_000));
            let path = desk.path.clone();
            desk.save_with(&path, vec![plate], None).unwrap();
            desk
        }

        fn footage(&self, name: &str, bytes: &[u8]) -> BaezAsset {
            let source = self.dir.path().join("footage").join(name);
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            fs::write(&source, bytes).unwrap();
            BaezAsset {
                name: format!("assets/{name}"),
                source,
            }
        }

        fn save_with(
            &mut self,
            path: &Path,
            assets: Vec<BaezAsset>,
            cancel: Option<&AtomicBool>,
        ) -> Result<(), ProjectError> {
            let job = WriteJob {
                progress: None,
                cancel,
            };
            let saved = self.project.contents().embed(assets).write(path, job)?;
            self.project.saved(&saved);
            Ok(())
        }
    }

    /// Everything in a file, read to the end (so every checksum is right); of
    /// what is larger than a gigabyte only that it is there.
    fn all_of(zip: &mut ZipArchive<impl Read + Seek>) -> BTreeMap<String, Vec<u8>> {
        (0..zip.len())
            .map(|i| {
                let mut entry = zip.by_index(i).unwrap();
                let mut bytes = Vec::new();
                if entry.size() < 1 << 30 {
                    entry.read_to_end(&mut bytes).unwrap();
                }
                (entry.name().unwrap().into_owned(), bytes)
            })
            .collect()
    }

    fn contents(path: &Path) -> BTreeMap<String, Vec<u8>> {
        let file = fs::File::open(path).unwrap();
        all_of(&mut project_zip(&file, path).unwrap())
    }

    /// As any other program reads it.
    fn plain_contents(path: &Path) -> BTreeMap<String, Vec<u8>> {
        all_of(&mut ZipArchive::new(fs::File::open(path).unwrap()).unwrap())
    }

    /// An archive, as footage may be one: its own end record must not be taken
    /// for the project's.
    fn archive() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        zip.start_file("project.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish().unwrap().into_inner()
    }

    /// The save is added to what is there: no byte of it changes, any program
    /// reads the result, and nothing is left next to it.
    #[test]
    fn a_save_is_added_at_the_end() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        let mut before = fs::read(&path).unwrap();
        let id = file_id(&path).unwrap();
        for (i, comp) in ["/B", "/C", "/D"].into_iter().enumerate() {
            make(&mut desk.project, comp);
            let more = desk.footage(&format!("{i}.mov"), &noise(10 + i as u64, 500));
            desk.save_with(&path, vec![more], None).unwrap();
            let now = fs::read(&path).unwrap();
            assert!(now.starts_with(&before), "{comp}: something was changed");
            assert!(now.len() < before.len() + 20_000, "{comp}: copied");
            assert_eq!(plain_contents(&path), contents(&path));
            assert_eq!(contents(&path)["assets/plate.mov"], noise(1, 30_000));
            let opened = Project::open(&path).unwrap();
            assert!(has(&opened, comp) && has(&opened, "/A") && !opened.had_unfinished_save());
            assert_eq!(file_id(&path).as_deref(), Some(&*id));
            before = now;
        }
        assert_eq!(contents(&path).keys().filter(|n| *n == MANIFEST).count(), 1);
        // Nobody else saved it: the next save is not told so.
        assert_eq!(
            desk.project.origin.as_ref().unwrap().stamp,
            container::stamp(&path)
        );
        assert!(!team_folder(&path).exists());
    }

    /// Images of the disk after a power cut in the middle of `steps`, done to
    /// `before`: what was settled is there; of the rest, any part.
    fn power_cuts(before: &[u8], steps: &[Step], tries: usize) -> Vec<(bool, Vec<u8>)> {
        fn apply(disk: &mut Vec<u8>, step: &Step) {
            match step {
                Step::Write(at, bytes) => {
                    let at = *at as usize;
                    disk.resize(disk.len().max(at + bytes.len()), 0);
                    disk[at..at + bytes.len()].copy_from_slice(bytes);
                }
                Step::Cut(len) => disk.resize(*len as usize, 0),
                Step::Settle => {}
            }
        }
        let mut seed = 7;
        let mut out = Vec::new();
        let mut settled = before.to_vec();
        let epochs: Vec<&[Step]> = steps.split(|s| matches!(s, Step::Settle)).collect();
        for (i, epoch) in epochs.iter().enumerate() {
            // The directory is small: down to parts of a record of it. The
            // rest as disks do it, more or less.
            let piece = if i == 0 { 64 } else { 8 };
            let mut all = settled.clone();
            epoch.iter().for_each(|step| apply(&mut all, step));
            // Written in order, and cut off anywhere.
            for _ in 0..tries {
                let mut disk = settled.clone();
                let stop = pick(&mut seed, epoch.len() + 1);
                epoch[..stop].iter().for_each(|step| apply(&mut disk, step));
                if let Some(Step::Write(at, bytes)) = epoch.get(stop) {
                    let part = &bytes[..pick(&mut seed, bytes.len())];
                    apply(&mut disk, &Step::Write(*at, part.to_vec()));
                }
                out.push((false, disk));
            }
            // Written in any order: pieces are missing.
            for round in 0..tries {
                let mut disk = settled.clone();
                disk.resize(all.len().max(settled.len()), 0);
                let from = settled.len().min(all.len());
                let keep = 1 + round % 9;
                for start in (from..all.len()).step_by(piece) {
                    // Of the directory most is there, more often than not.
                    let there = match i {
                        0 => pick(&mut seed, 10) < keep,
                        _ => pick(&mut seed, 60) >= keep / 2,
                    };
                    if there {
                        let end = (start + piece).min(all.len());
                        disk[start..end].copy_from_slice(&all[start..end]);
                    }
                }
                out.push((false, disk));
            }
            settled = all;
            // After the last one the save is there, whole.
            out.push((i + 1 >= epochs.len() - 1, settled.clone()));
        }
        out
    }

    /// A power cut anywhere in a save, whatever of it reached the disk: the
    /// project opens as it was saved before or as it was being saved, whole,
    /// and the next save puts the file in order.
    #[test]
    fn a_power_cut_leaves_the_save_before_or_the_new_one() {
        LEFT_AFTER.set(Some(Duration::ZERO));
        let mut desk = Desk::new();
        let path = desk.path.clone();
        // (Before it, one that is at the end already.)
        make(&mut desk.project, "/B");
        desk.save_with(&path, vec![], None).unwrap();
        let before = fs::read(&path).unwrap();
        let old = contents(&path);
        make(&mut desk.project, "/New");
        let mut nested = noise(3, 2000);
        nested.extend(archive());
        nested.extend(noise(4, 3000));
        let assets = vec![
            desk.footage("title.zip", &archive()),
            desk.footage("nested.dat", &nested),
        ];
        STEPS.set(Some(Vec::new()));
        desk.save_with(&path, assets, None).unwrap();
        let steps = STEPS.take().unwrap();
        let new = contents(&path);
        assert!(old != new && new["assets/title.zip"] == archive());
        let settled = steps.iter().filter(|s| matches!(s, Step::Settle)).count();
        assert_eq!(settled, 2, "the entries, then the directory");

        let elsewhere = tempfile::tempdir().unwrap();
        let (mut olds, mut news) = (0, 0);
        for (i, (whole, disk)) in power_cuts(&before, &steps, 120).into_iter().enumerate() {
            let torn = elsewhere.path().join(format!("{i}.baez"));
            fs::write(&torn, &disk).unwrap();
            // With what says where the file ended, or moved without it.
            let team = team_folder(&torn);
            if i % 2 == 0 {
                fs::create_dir(&team).unwrap();
                fs::write(team.join(SavingLock::NOTE), before.len().to_string()).unwrap();
                // (And what macOS adds on a disk without attributes.)
                fs::write(team.join("._saving"), b"").unwrap();
            }
            let now = contents(&torn);
            assert!(now == old || now == new, "{i}: neither");
            assert!(!whole || now == new, "{i}: lost after it was done");
            match now == new {
                true => news += 1,
                false => olds += 1,
            }
            let mut opened = Project::open(&torn).unwrap();
            assert_eq!(has(&opened, "/New"), now == new);
            assert_eq!(
                opened.had_unfinished_save(),
                disk.len() != before.len() && now == old
            );
            if i % 5 == 0 {
                make(&mut opened, "/After");
                opened.save().unwrap();
                let plain = plain_contents(&torn);
                assert_eq!(plain["assets/plate.mov"], noise(1, 30_000));
                assert!(!team.exists(), "what the interrupted one left");
                let again = Project::open(&torn).unwrap();
                assert!(has(&again, "/After") && !again.had_unfinished_save());
            }
            fs::remove_file(&torn).unwrap();
            let _ = fs::remove_dir_all(&team);
        }
        assert!(olds > 100 && news > 5, "{olds} old, {news} new");
    }

    /// Somebody puts another file in the place of the one that is written into
    /// (an earlier version, which does not know the lock): the save is done
    /// again, into that one, with what is in it.
    #[test]
    fn a_file_replaced_meanwhile_is_saved_into_again() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        make(&mut desk.project, "/Ours");
        let more = desk.footage("ours.mov", &noise(9, 5000));
        let other = path.clone();
        meanwhile(When::Settle, move || {
            let theirs = std::thread::spawn(move || {
                AT_END.set(Some(false));
                EARLIER_VERSION.set(true);
                let mut project = Project::open(&other).unwrap();
                assert!(!has(&project, "/Ours"), "not there yet");
                make(&mut project, "/Theirs");
                project.save().unwrap();
            });
            theirs.join().unwrap();
        });
        desk.save_with(&path, vec![more], None).unwrap();
        let now = Project::open(&path).unwrap();
        assert!(has(&now, "/Ours") && has(&now, "/Theirs") && !now.had_unfinished_save());
        assert!(has(&desk.project, "/Theirs"), "and in the open project");
        assert_eq!(plain_contents(&path)["assets/ours.mov"], noise(9, 5000));
        assert!(!team_folder(&path).exists());
    }

    /// The lock kept nobody out, and somebody else began at the same place: what
    /// they wrote over it is found, and both are in the file afterwards.
    #[test]
    fn a_save_that_is_written_over_is_done_again() {
        LEFT_AFTER.set(Some(Duration::from_millis(20)));
        let desk = Desk::new();
        let path = desk.path.clone();
        let before = fs::metadata(&path).unwrap().len();
        // Theirs, from the same state of the file on.
        let copy = desk.dir.path().join("Copy.baez");
        fs::copy(&path, &copy).unwrap();
        let mut theirs = Project::open(&copy).unwrap();
        for i in 0..40 {
            make(&mut theirs, &format!("/Theirs{i}"));
        }
        let added = desk.footage("theirs.mov", &noise(8, 9000));
        let contents = theirs.contents().embed(vec![added]);
        contents.write(&copy, WriteJob::default()).unwrap();
        let theirs = fs::read(&copy).unwrap()[before as usize..].to_vec();
        let over = |from: usize, to: usize| {
            let (path, part) = (path.clone(), theirs[from..to].to_vec());
            move || {
                let file = fs::File::options().write(true).open(path).unwrap();
                write_at(&file, before + from as u64, &part).unwrap();
            }
        };

        // All of it, after ours or before our directory; it is longer.
        for (when, name) in [(When::Written, "/After"), (When::Settle, "/Between")] {
            fs::write(&path, &fs::read(&copy).unwrap()[..before as usize]).unwrap();
            let mut ours = Project::open(&path).unwrap();
            make(&mut ours, name);
            meanwhile(when, over(0, theirs.len()));
            ours.save().unwrap();
            let now = Project::open(&path).unwrap();
            assert!(has(&now, name) && has(&now, "/A") && !now.had_unfinished_save());
            // Between, ours went over their directory: they find that out.
            if when == When::Written {
                assert!(has(&now, "/Theirs39") && has(&ours, "/Theirs39"));
                assert_eq!(plain_contents(&path)["assets/theirs.mov"], noise(8, 9000));
            }
            assert_eq!(plain_contents(&path)["assets/plate.mov"], noise(1, 30_000));
            assert!(!team_folder(&path).exists());
        }

        // A part of it, which leaves a directory that looks right.
        for (from, to) in [(0, 4), (3000, 3001), (5000, 6000)] {
            fs::write(&path, &fs::read(&copy).unwrap()[..before as usize]).unwrap();
            let mut ours = Project::open(&path).unwrap();
            make(&mut ours, "/Ours");
            let more = desk.footage("ours.mov", &noise(9, 7000));
            let contents = ours.contents().embed(vec![more]);
            meanwhile(When::Written, over(from, to));
            contents.write(&path, WriteJob::default()).unwrap();
            assert!(has(&Project::open(&path).unwrap(), "/Ours"));
            let all = plain_contents(&path);
            assert_eq!(all["assets/plate.mov"], noise(1, 30_000));
            assert_eq!(all["assets/ours.mov"], noise(9, 7000));
        }
    }

    /// Somebody saved between the look at what is in the file and the first
    /// byte: that is not written over.
    #[test]
    fn a_save_that_came_first_is_not_written_over() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        make(&mut desk.project, "/Ours");
        let other = path.clone();
        meanwhile(When::Noted, move || {
            let first = std::thread::spawn(move || {
                AT_END.set(Some(true));
                KEPT_OUT_BY.set(KeptOutBy::Nothing);
                let mut project = Project::open(&other).unwrap();
                make(&mut project, "/First");
                project.save().unwrap();
            });
            first.join().unwrap();
        });
        desk.save_with(&path, vec![], None).unwrap();
        let now = Project::open(&path).unwrap();
        assert!(has(&now, "/Ours") && has(&now, "/First"));
        assert!(!team_folder(&path).exists());
    }

    /// One that stands still for long is taken for an interrupted one. It gives
    /// way when it goes on.
    #[test]
    fn a_save_that_was_taken_over_gives_way() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        make(&mut desk.project, "/Slow");
        let other = path.clone();
        meanwhile(When::Settle, move || {
            let next = std::thread::spawn(move || {
                AT_END.set(Some(true));
                KEPT_OUT_BY.set(KeptOutBy::Note);
                LEFT_AFTER.set(Some(Duration::from_millis(20)));
                let mut project = Project::open(&other).unwrap();
                make(&mut project, "/Next");
                project.save().unwrap();
            });
            next.join().unwrap();
        });
        desk.save_with(&path, vec![], None).unwrap();
        let now = Project::open(&path).unwrap();
        assert!(has(&now, "/Slow") && has(&now, "/Next") && !now.had_unfinished_save());
        assert!(!team_folder(&path).exists());
    }

    /// A share gives the lock to everybody: the note keeps them apart, also
    /// where an interrupted save left one, and nothing is lost.
    #[test]
    fn a_lock_that_everybody_gets_loses_nothing() {
        kept_apart_by([KeptOutBy::Note, KeptOutBy::Note]);
    }

    /// Nor does one that is an error for one of them: it waits as well, and
    /// does not copy the whole file each time.
    #[test]
    fn a_lock_that_is_an_error_loses_nothing() {
        kept_apart_by([KeptOutBy::NoteWithoutLocks, KeptOutBy::Lock]);
    }

    fn kept_apart_by(kept_out_by: [KeptOutBy; 2]) {
        const SAVES: usize = 40;
        let desk = Desk::new();
        let path = desk.path.clone();
        let team = team_folder(&path);
        fs::create_dir(&team).unwrap();
        let end = fs::metadata(&path).unwrap().len();
        fs::write(team.join(SavingLock::NOTE), end.to_string()).unwrap();
        fs::write(&path, [fs::read(&path).unwrap(), noise(2, 5000)].concat()).unwrap();
        assert!(Project::open(&path).unwrap().had_unfinished_save());
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let savers = [("A", kept_out_by[0]), ("B", kept_out_by[1])].map(|(who, by)| {
                let path = &path;
                scope.spawn(move || {
                    AT_END.set(Some(true));
                    KEPT_OUT_BY.set(by);
                    LEFT_AFTER.set(Some(Duration::from_secs(1)));
                    let mut project = Project::open(path).unwrap();
                    for i in 0..SAVES {
                        make(&mut project, &format!("/{who}x{i}"));
                        project.save().unwrap();
                    }
                })
            });
            let reader = scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    assert!(has(&Project::open(&path).unwrap(), "/A"));
                    contents(&path);
                }
            });
            for saver in savers {
                saver.join().unwrap();
            }
            done.store(true, Ordering::Release);
            reader.join().unwrap();
        });
        let all = Project::open(&path).unwrap();
        for who in ["A", "B"] {
            for i in 0..SAVES {
                assert!(has(&all, &format!("/{who}x{i}")), "{who} {i}");
            }
        }
        assert_eq!(plain_contents(&path)["assets/plate.mov"], noise(1, 30_000));
        assert!(!all.had_unfinished_save() && !team.exists());
    }

    /// Somebody writes the whole file anew, which takes long and does not show
    /// in the project's file: nobody takes over from them. Once nothing happens
    /// somebody does, and theirs does not take the place of what was saved
    /// since.
    #[test]
    fn a_new_file_in_the_making_is_waited_for() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        LEFT_AFTER.set(Some(Duration::from_millis(1500)));
        KEPT_OUT_BY.set(KeptOutBy::Note);
        let slow = SavingLock::take(&path, None).unwrap();
        let temp = super::super::temp_path(&path);
        let (stop, cancel) = (AtomicBool::new(false), AtomicBool::new(false));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut file = fs::File::create(&temp).unwrap();
                while !stop.load(Ordering::Acquire) {
                    file.write_all(&noise(1, 1000)).unwrap();
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            scope.spawn(|| {
                std::thread::sleep(Duration::from_secs(4));
                cancel.store(true, Ordering::Release);
            });
            assert!(SavingLock::take(&path, Some(&cancel)).is_none());
            assert!(slow.is_ours());
            stop.store(true, Ordering::Release);
        });
        make(&mut desk.project, "/Next");
        desk.save_with(&path, vec![], None).unwrap();
        assert!(!slow.is_ours());
        fs::remove_file(temp).unwrap();
        assert!(has(&Project::open(&path).unwrap(), "/Next"));
    }

    /// What systems and file servers leave in the folder is nobody's edit: a
    /// large file is put in order all the same, and the folder goes.
    #[test]
    fn what_a_system_leaves_in_the_folder_is_nobodys() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        let team = team_folder(&path);
        fs::create_dir(&team).unwrap();
        let left = [".smbdeleteAAA0001", "._saving.lock", ".DS_Store"].map(|n| team.join(n));
        for name in &left {
            fs::write(name, "").unwrap();
        }
        let gone = left.clone();
        // (As on the share: once whoever had it open closed it.)
        let share = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            for name in gone {
                let _ = fs::remove_file(name);
            }
        });
        for i in 0..4 {
            let again = desk.footage("plate.mov", &noise(30 + i, 30_000));
            desk.save_with(&path, vec![again], None).unwrap();
        }
        share.join().unwrap();
        assert!(fs::metadata(&path).unwrap().len() < 45_000);
        assert!(!team.exists());
    }

    /// Stopped, or failed because the footage cannot be read: the file is as it
    /// was, to the byte.
    #[test]
    fn a_save_that_fails_leaves_the_file_as_it_was() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        let before = fs::read(&path).unwrap();
        make(&mut desk.project, "/B");
        let more = desk.footage("more.mov", &noise(5, 100_000));
        let gone = BaezAsset {
            name: "assets/gone.mov".into(),
            source: desk.dir.path().join("gone.mov"),
        };
        let failed = desk.save_with(&path, vec![more.clone(), gone], None);
        assert!(matches!(failed, Err(ProjectError::Io { .. })), "{failed:?}");
        assert_eq!(fs::read(&path).unwrap(), before);
        let stop = AtomicBool::new(true);
        let stopped = desk.save_with(&path, vec![more.clone()], Some(&stop));
        assert!(
            matches!(stopped, Err(ProjectError::Cancelled)),
            "{stopped:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!team_folder(&path).exists());
        desk.save_with(&path, vec![more], None).unwrap();
        assert!(has(&Project::open(&path).unwrap(), "/B"));
    }

    /// The share did not answer, or the computer slept, in the middle of a save,
    /// and somebody else saved in our place meanwhile: ours goes on after it, or
    /// leaves it alone if it is stopped or fails.
    #[test]
    fn a_save_that_stood_still_leaves_what_was_saved_meanwhile() {
        #[derive(Clone, Copy, PartialEq)]
        enum Then {
            GoesOn,
            Stopped,
            Fails,
        }
        for then in [Then::GoesOn, Then::Stopped, Then::Fails] {
            KEPT_OUT_BY.set(KeptOutBy::Note);
            LEFT_AFTER.set(Some(Duration::from_millis(20)));
            let mut desk = Desk::new();
            let path = desk.path.clone();
            make(&mut desk.project, "/Ours");
            let ours = desk.footage("ours.mov", &noise(9, 3_000_000));
            let gone = desk.footage("gone.mov", &noise(9, 10));
            let theirs = desk.footage("theirs.mov", &noise(8, 9000));
            let (stop, slept) = (AtomicBool::new(false), AtomicBool::new(false));
            let sleep = |done: u64, _: u64, _: &str| {
                if done == 0 || slept.swap(true, Ordering::AcqRel) {
                    return;
                }
                let (path, theirs) = (&path, theirs.clone());
                std::thread::scope(|scope| {
                    scope.spawn(move || {
                        AT_END.set(Some(true));
                        KEPT_OUT_BY.set(KeptOutBy::Note);
                        LEFT_AFTER.set(Some(Duration::from_millis(20)));
                        let mut project = Project::open(path).unwrap();
                        assert!(!has(&project, "/Ours"), "not there yet");
                        make(&mut project, "/Theirs");
                        let contents = project.contents().embed(vec![theirs]);
                        contents.write(path, WriteJob::default()).unwrap();
                    });
                });
                match then {
                    Then::GoesOn => {}
                    Then::Stopped => stop.store(true, Ordering::Release),
                    Then::Fails => fs::remove_file(&gone.source).unwrap(),
                }
            };
            let contents = desk.project.contents().embed(vec![ours, gone.clone()]);
            let job = WriteJob {
                progress: Some(&sleep),
                cancel: Some(&stop),
            };
            let saved = contents.write(&path, job);
            assert!(slept.load(Ordering::Acquire));
            assert_eq!(saved.is_ok(), then == Then::GoesOn, "{saved:?}");
            let now = Project::open(&path).unwrap();
            assert!(has(&now, "/Theirs") && !now.had_unfinished_save());
            assert_eq!(has(&now, "/Ours"), then == Then::GoesOn);
            assert_eq!(plain_contents(&path)["assets/theirs.mov"], noise(8, 9000));
            assert!(!team_folder(&path).exists());
        }
    }

    /// Several people save at once, one of them puts a new file in the place of
    /// the old one (a smaller file, a disk that clones): everything is in it. Whoever reads it
    /// meanwhile reads a whole save, and is not told of an unfinished one.
    #[test]
    fn people_who_save_at_once_lose_nothing() {
        let desk = Desk::new();
        let path = desk.path.clone();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let savers: Vec<_> = (0..4)
                .map(|who| {
                    let path = &path;
                    scope.spawn(move || {
                        AT_END.set(Some(who != 3));
                        let mut project = Project::open(path).unwrap();
                        for i in 0..6 {
                            make(&mut project, &format!("/P{who}x{i}"));
                            project.save().unwrap();
                        }
                    })
                })
                .collect();
            let reader = scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    let now = Project::open(&path).unwrap();
                    assert!(has(&now, "/A") && !now.had_unfinished_save());
                    assert!(file_id(&path).is_some());
                }
            });
            for saver in savers {
                saver.join().unwrap();
            }
            done.store(true, Ordering::Release);
            reader.join().unwrap();
        });
        let all = Project::open(&path).unwrap();
        for who in 0..4 {
            for i in 0..6 {
                assert!(has(&all, &format!("/P{who}x{i}")), "{who} {i}");
            }
        }
        assert_eq!(plain_contents(&path)["assets/plate.mov"], noise(1, 30_000));
    }

    /// What nothing is in any more goes once nobody has the project open, and
    /// only when it is a good part of the file.
    #[test]
    fn a_file_is_put_in_order_when_nobody_has_it_open() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        assert!(!tidy(&path, None, None).unwrap(), "nothing to do");
        // Somebody has it open (the folder is there, with their edits): nobody
        // waits for a save until all of it is written anew.
        fs::create_dir_all(team_folder(&path).join("updates")).unwrap();
        let mut sizes = Vec::new();
        for i in 0..5 {
            let again = desk.footage("plate.mov", &noise(20 + i, 30_000));
            desk.save_with(&path, vec![again], None).unwrap();
            sizes.push(fs::metadata(&path).unwrap().len());
        }
        let grown = |s: &[u64]| (30_000..35_000).contains(&(s[1] - s[0]));
        assert!(sizes.windows(2).all(grown), "{sizes:?}");
        let all = contents(&path);
        let id = file_id(&path);
        assert!(tidy(&path, None, None).unwrap());
        assert!(fs::metadata(&path).unwrap().len() < 45_000);
        assert_eq!(contents(&path), all);
        assert_eq!(file_id(&path), id);
        make(&mut desk.project, "/B");
        desk.save_with(&path, vec![], None).unwrap();
        assert!(has(&Project::open(&path).unwrap(), "/B"));

        // By itself where nobody could have it open (`bae mcp`).
        fs::remove_dir_all(team_folder(&path)).unwrap();
        for i in 0..4 {
            let again = desk.footage("plate.mov", &noise(30 + i, 30_000));
            desk.save_with(&path, vec![again], None).unwrap();
            assert!(fs::metadata(&path).unwrap().len() < 100_000);
        }
        assert_eq!(contents(&path)["assets/plate.mov"], noise(33, 30_000));
    }

    /// While somebody on Windows reads it, a file that is due to be put in order
    /// cannot be replaced (a Mac on the same share says it is busy): the save
    /// goes on at its end.
    #[test]
    fn a_file_somebody_reads_is_saved_into() {
        let mut desk = Desk::new();
        let path = desk.path.clone();
        for i in 0..4 {
            READ_BY_OTHERS.set(i > 0);
            let again = desk.footage("plate.mov", &noise(40 + i, 30_000));
            desk.save_with(&path, vec![again], None).unwrap();
            assert_eq!(contents(&path)["assets/plate.mov"], noise(40 + i, 30_000));
        }
        READ_BY_OTHERS.set(false);
        assert!(fs::metadata(&path).unwrap().len() > 100_000);
        assert!(super::super::temps(&path).is_empty());
        // Nobody reads it any more.
        assert!(tidy(&path, None, None).unwrap());
        assert_eq!(contents(&path)["assets/plate.mov"], noise(43, 30_000));
        assert!(fs::metadata(&path).unwrap().len() < 45_000);
    }

    /// Beyond 4 GiB: the places of the entries do not fit into 32 bits.
    #[cfg(unix)]
    #[test]
    fn a_save_beyond_four_gigabytes() {
        const FAR: u64 = 5 << 30;
        let mut desk = Desk::new();
        let path = desk.path.clone();
        // The same file, behind a sparse one of five gigabytes.
        const HUGE: &[u8] = b"assets/huge.mov";
        let id = file_id(&path).unwrap();
        let small = fs::read(&path).unwrap();
        let end = end_record(&fs::File::open(&path).unwrap(), small.len() as u64);
        let at = end.unwrap().unwrap().directory as usize;
        let start = 30 + HUGE.len() as u64 + FAR;
        let mut local = b"PK\x03\x04".to_vec();
        local.extend([45, 0]);
        local.resize(26, 0);
        local.extend((HUGE.len() as u16).to_le_bytes());
        local.extend([0; 2]);
        local.extend(HUGE);
        let mut huge = RECORD.to_vec();
        huge.resize(RECORD_LEN, 0);
        huge[20..28].fill(0xff);
        huge[28..30].copy_from_slice(&(HUGE.len() as u16).to_le_bytes());
        huge[30..32].copy_from_slice(&20_u16.to_le_bytes());
        huge.extend(HUGE);
        huge.extend([1, 0, 16, 0]);
        huge.extend(FAR.to_le_bytes());
        huge.extend(FAR.to_le_bytes());
        let mut records = vec![moved(&huge, 0)];
        records.extend(Records(&small[at..]).map(|r| moved(r, start)));
        let directory = records.concat();
        let file = fs::File::create(&path).unwrap();
        write_at(&file, 0, &local).unwrap();
        write_at(&file, start, &small[..at]).unwrap();
        let mut rest = directory.clone();
        rest.extend(end_bytes(
            start + at as u64,
            directory.len() as u64,
            records.len() as u64,
            &id,
        ));
        // (Without the space that says there is a link.)
        rest.truncate(rest.len() - 1);
        let len = LINKED_COMMENT - 1;
        let comment = rest.len() - len - 2;
        rest[comment..comment + 2].copy_from_slice(&(len as u16).to_le_bytes());
        write_at(&file, start + at as u64, &rest).unwrap();
        drop(file);
        assert!(has(&Project::open(&path).unwrap(), "/A"));

        desk.project = Project::open(&path).unwrap();
        for comp in ["/B", "/C"] {
            make(&mut desk.project, comp);
            let more = desk.footage(&format!("{}.mov", &comp[1..]), &noise(6, 900));
            desk.save_with(&path, vec![more], None).unwrap();
            assert_eq!(plain_contents(&path), contents(&path));
            assert_eq!(contents(&path)["assets/plate.mov"], noise(1, 30_000));
            assert!(has(&Project::open(&path).unwrap(), comp));
        }
        assert!(contents(&path).contains_key("assets/huge.mov"));
        let whole = fs::metadata(&path).unwrap().len();
        assert!(whole > FAR && whole < start + 200_000, "{whole}");
        // Cut off in the middle of the next one.
        let whole = fs::metadata(&path).unwrap().len();
        let file = fs::File::options().write(true).open(&path).unwrap();
        write_at(&file, whole, &noise(8, 5000)).unwrap();
        let opened = Project::open(&path).unwrap();
        assert!(has(&opened, "/C") && opened.had_unfinished_save());
    }
}

//! Hearing from the system that files were saved, without asking again and
//! again: kqueue on macOS, `ReadDirectoryChangesW` on Windows.
//!
//! Most programs save beside a file and then put the new one in its place, so
//! what is watched is the folder; the file itself too, for those that write
//! into it. What another computer writes on a network drive may go unheard.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Files somebody wants to hear about.
#[derive(Debug)]
pub struct Watch {
    system: system::Watch,
    files: BTreeSet<PathBuf>,
}

/// Ends the waiting of its [`Watch`], from any thread.
#[derive(Clone, Debug)]
pub struct Waker(Arc<system::Queue>);

impl Waker {
    pub fn wake(&self) {
        self.0.wake();
    }
}

impl Watch {
    pub fn new() -> std::io::Result<(Self, Waker)> {
        let queue = Arc::new(system::Queue::new()?);
        let system = system::Watch::new(queue.clone());
        let files = BTreeSet::new();
        Ok((Self { system, files }, Waker(queue)))
    }

    /// From now on these files, in place of those before. One that is not there
    /// is waited for, if its folder is.
    pub fn set(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        let files = files.into_iter().filter(|f| folder(f).is_some()).collect();
        if self.files != files {
            self.files = files;
            self.system.set(&self.files);
        }
    }

    /// The files something happened to, or in whose folder something did:
    /// whether they changed is for the caller to look at. None when somebody
    /// woke it, or after `limit`.
    pub fn wait(&mut self, limit: Option<Duration>) -> Vec<PathBuf> {
        self.system.wait(&self.files, limit)
    }
}

/// A [`Watch`] is made on one thread and waits on another; a [`Waker`] is anybody's.
const _: () = {
    const fn moves<T: Send>() {}
    const fn shared<T: Send + Sync>() {}
    moves::<Watch>();
    shared::<Waker>();
};

/// The folder `file` is in, if it is a whole path.
fn folder(file: &Path) -> Option<&Path> {
    file.parent().filter(|f| f.is_absolute())
}

/// The folders of `files`.
#[cfg(any(target_os = "macos", windows))]
fn folders(files: &BTreeSet<PathBuf>) -> BTreeSet<&Path> {
    files.iter().filter_map(|f| folder(f)).collect()
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::collections::HashMap;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;

    /// As many files are watched themselves; the folders of the others are.
    /// (A program may have 256 files open.)
    const FILES: usize = 64;

    #[derive(Debug)]
    pub struct Queue(OwnedFd);

    /// Of nothing.
    fn event(ident: usize, filter: i16, flags: u16, fflags: u32) -> libc::kevent {
        libc::kevent {
            ident,
            filter,
            flags,
            fflags,
            data: 0,
            udata: std::ptr::null_mut(),
        }
    }

    impl Queue {
        pub fn new() -> std::io::Result<Self> {
            // SAFETY: takes nothing.
            let fd = unsafe { libc::kqueue() };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: just opened, and nobody else's.
            let queue = Self(unsafe { OwnedFd::from_raw_fd(fd) });
            let wake = event(0, libc::EVFILT_USER, libc::EV_ADD | libc::EV_CLEAR, 0);
            queue.change(wake)?;
            Ok(queue)
        }

        fn change(&self, change: libc::kevent) -> std::io::Result<()> {
            let fd = self.0.as_raw_fd();
            // SAFETY: one change is read, no event written.
            let done =
                unsafe { libc::kevent(fd, &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
            match done {
                0.. => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            }
        }

        pub fn wake(&self) {
            let _ = self.change(event(0, libc::EVFILT_USER, 0, libc::NOTE_TRIGGER));
        }

        /// The files something happened to; empty after `limit`.
        fn events(&self, limit: Option<Duration>) -> Vec<RawFd> {
            let limit = limit.map(|l| libc::timespec {
                tv_sec: l.as_secs().min(1 << 30) as libc::time_t,
                tv_nsec: libc::c_long::from(l.subsec_nanos()),
            });
            let limit = limit.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
            let mut events = [event(0, 0, 0, 0); 32];
            // SAFETY: no change is read, and at most as many events are written
            // as there is room for; `limit` is null or outlives the call.
            let count = unsafe {
                libc::kevent(
                    self.0.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as libc::c_int,
                    limit,
                )
            };
            let events = &events[..usize::try_from(count).unwrap_or(0)];
            let files = events.iter().filter(|e| e.filter == libc::EVFILT_VNODE);
            files.map(|e| e.ident as RawFd).collect()
        }
    }

    #[derive(Debug)]
    pub struct Watch {
        queue: Arc<Queue>,
        /// The folders and files heard of, by path.
        open: HashMap<PathBuf, OwnedFd>,
    }

    impl Watch {
        pub fn new(queue: Arc<Queue>) -> Self {
            let open = HashMap::new();
            Self { queue, open }
        }

        pub fn set(&mut self, files: &BTreeSet<PathBuf>) {
            let folders = folders(files);
            let kept = |p: &Path| folders.contains(p) || files.contains(p);
            self.open.retain(|path, _| kept(path));
            for path in folders {
                self.hear(path);
            }
            for path in files.iter().take(FILES) {
                self.hear(path);
            }
        }

        /// (Closing a file ends its events.)
        fn hear(&mut self, path: &Path) {
            if self.open.contains_key(path) {
                return;
            }
            let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
                return;
            };
            // Only for its events: a drive can still be ejected.
            let how = libc::O_EVTONLY | libc::O_CLOEXEC;
            // SAFETY: `name` is a NUL-terminated path.
            let fd = unsafe { libc::open(name.as_ptr(), how) };
            if fd < 0 {
                return;
            }
            // SAFETY: just opened, and nobody else's.
            let file = unsafe { OwnedFd::from_raw_fd(fd) };
            // (Its time may be set after it was written.)
            let what = libc::NOTE_WRITE
                | libc::NOTE_EXTEND
                | libc::NOTE_ATTRIB
                | libc::NOTE_DELETE
                | libc::NOTE_RENAME;
            let flags = libc::EV_ADD | libc::EV_CLEAR;
            let watched = event(fd as usize, libc::EVFILT_VNODE, flags, what);
            if self.queue.change(watched).is_ok() {
                self.open.insert(path.to_owned(), file);
            }
        }

        pub fn wait(&mut self, files: &BTreeSet<PathBuf>, limit: Option<Duration>) -> Vec<PathBuf> {
            let events = self.queue.events(limit);
            let heard = |p: &Path| {
                let file = self.open.get(p);
                file.is_some_and(|f| events.contains(&f.as_raw_fd()))
            };
            let changed = |f: &&PathBuf| heard(f) || folder(f).is_some_and(heard);
            let changed: Vec<PathBuf> = files.iter().filter(changed).cloned().collect();
            // What has the name now may be another file, or another folder.
            for path in &changed {
                self.open.remove(path);
            }
            for folder in changed.iter().filter_map(|f| folder(f)) {
                if !same(folder, self.open.get(folder)) {
                    self.open.remove(folder);
                }
            }
            self.set(files);
            changed
        }
    }

    /// Whether `open` is what is at `path` now.
    fn same(path: &Path, open: Option<&OwnedFd>) -> bool {
        use std::os::unix::fs::MetadataExt;
        let there = std::fs::metadata(path).map(|m| (m.dev(), m.ino()));
        let open = open.and_then(|f| f.try_clone().ok());
        let open = open.and_then(|f| std::fs::File::from(f).metadata().ok());
        there.ok() == open.map(|m| (m.dev(), m.ino()))
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::collections::HashMap;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
        PostQueuedCompletionStatus,
    };

    #[derive(Debug)]
    pub struct Queue(OwnedHandle);

    /// The key of [`Queue::wake`].
    const WOKEN: usize = 0;

    impl Queue {
        pub fn new() -> std::io::Result<Self> {
            // SAFETY: a port of no file.
            let port =
                unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, std::ptr::null_mut(), 0, 1) };
            if port.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: just made, and nobody else's.
            Ok(Self(unsafe { OwnedHandle::from_raw_handle(port) }))
        }

        fn raw(&self) -> HANDLE {
            self.0.as_raw_handle()
        }

        pub fn wake(&self) {
            // SAFETY: the port is open; there is nothing to write to.
            unsafe { PostQueuedCompletionStatus(self.raw(), 0, WOKEN, std::ptr::null()) };
        }

        /// The key of the next folder something happened in, and the length of
        /// what it says; `None` when it is `end`.
        fn next(&self, end: Option<Instant>) -> Option<(usize, u32)> {
            const FOREVER: u32 = u32::MAX;
            let limit = end.map_or(FOREVER, |end| {
                let left = end.saturating_duration_since(Instant::now());
                let left = u32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(FOREVER);
                left.min(FOREVER - 1)
            });
            let (mut length, mut key) = (0, WOKEN);
            let mut of: *mut OVERLAPPED = std::ptr::null_mut();
            // SAFETY: the port is open, all three can be written to.
            let ok = unsafe {
                GetQueuedCompletionStatus(self.raw(), &mut length, &mut key, &mut of, limit)
            };
            // (A folder that went away says so with an error.)
            (ok != 0 || !of.is_null()).then_some((key, if ok != 0 { length } else { 0 }))
        }
    }

    /// Room for what happened in a folder between two looks.
    const ROOM: usize = 16 << 10;

    /// As long a [`Watch`] that goes waits for what the system still writes to.
    const LAST: Duration = Duration::from_millis(200);

    /// What the system writes to while it looks at a folder: it stays where it is.
    #[repr(C, align(8))]
    struct Said {
        text: [u8; ROOM],
        of: OVERLAPPED,
    }

    // SAFETY: the pointers in its `OVERLAPPED` are the system's. It is in a `Box`,
    // and `Watch::said` keeps that, wherever the `Watch` is moved, until the port
    // has brought the call it was given to; only then somebody reads it.
    unsafe impl Send for Said {}

    impl std::fmt::Debug for Said {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Said")
        }
    }

    impl Said {
        /// The names in its first `length` bytes; `None` when there was no room
        /// for them all.
        fn names(&self, length: u32) -> Option<Vec<String>> {
            // NextEntryOffset, Action, FileNameLength, FileName.
            const NAME: usize = 12;
            let mut text = self.text.get(..length as usize)?;
            let mut names = Vec::new();
            loop {
                let number = |at: usize| {
                    let four = text.get(at..at + 4)?.try_into().ok()?;
                    Some(u32::from_ne_bytes(four) as usize)
                };
                let name = text.get(NAME..NAME + number(8)?)?.as_chunks().0;
                let name: Vec<u16> = name.iter().map(|c| u16::from_ne_bytes(*c)).collect();
                names.push(String::from_utf16_lossy(&name));
                match number(0)? {
                    0 => return Some(names),
                    next => text = text.get(next..)?,
                }
            }
        }
    }

    /// The folder at `path`, whose calls come to `queue` with `key`.
    fn open(path: &Path, queue: &Queue, key: usize) -> Option<OwnedHandle> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `name` is a NUL-terminated path; the rest are flags.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        // SAFETY: just opened, and nobody else's.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: both are open.
        let port = unsafe { CreateIoCompletionPort(handle.as_raw_handle(), queue.raw(), key, 0) };
        (!port.is_null()).then_some(handle)
    }

    /// Ends what the system does for a folder. Nobody waits here until that is
    /// over: it never would be, as the system notes the end of a call only when
    /// it is taken from the port, and nobody else than the one who waits takes it.
    fn let_go(folder: OwnedHandle) {
        // SAFETY: the folder is open; none of its calls is read here.
        unsafe { CancelIoEx(folder.as_raw_handle(), std::ptr::null()) };
    }

    #[derive(Debug)]
    pub struct Watch {
        queue: Arc<Queue>,
        /// By their keys, which are never used twice.
        open: HashMap<usize, (PathBuf, OwnedHandle)>,
        /// What the system may write to now, by the keys of the folders: those
        /// that were let go stay until the port has brought their last call.
        said: HashMap<usize, Box<Said>>,
        last: usize,
    }

    impl Watch {
        pub fn new(queue: Arc<Queue>) -> Self {
            Self {
                queue,
                open: HashMap::new(),
                said: HashMap::new(),
                last: WOKEN,
            }
        }

        pub fn set(&mut self, files: &BTreeSet<PathBuf>) {
            let folders = folders(files);
            let gone = |_: &usize, (path, _): &mut (PathBuf, _)| !folders.contains(path.as_path());
            for (_, (_, folder)) in self.open.extract_if(gone) {
                let_go(folder);
            }
            for path in folders {
                if self.open.values().any(|(p, _)| p == path) {
                    continue;
                }
                self.last += 1;
                if let Some(folder) = open(path, &self.queue, self.last) {
                    self.open.insert(self.last, (path.to_owned(), folder));
                    // SAFETY: bytes and an `OVERLAPPED`, for both of which 0 is a value.
                    let said = Box::new(unsafe { std::mem::zeroed::<Said>() });
                    self.listen(self.last, said);
                }
            }
        }

        /// The system writes down what happens next in the folder `key`; one it
        /// cannot do that for is not watched any more.
        fn listen(&mut self, key: usize, said: Box<Said>) {
            let Some((_, folder)) = self.open.get(&key) else {
                return;
            };
            let said = self.said.entry(key).insert_entry(said).into_mut();
            // SAFETY: as in `set`.
            said.of = unsafe { std::mem::zeroed() };
            // SAFETY: the folder is open; the text and the `OVERLAPPED` stay where
            // they are, in `self.said`, until the port has brought this call.
            let ok = unsafe {
                ReadDirectoryChangesW(
                    folder.as_raw_handle(),
                    said.text.as_mut_ptr().cast(),
                    ROOM as u32,
                    0,
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SIZE,
                    std::ptr::null_mut(),
                    &mut said.of,
                    None,
                )
            };
            // (The port hears nothing of a call that did not begin.)
            if ok == 0 {
                self.said.remove(&key);
                self.open.remove(&key);
            }
        }

        pub fn wait(&mut self, files: &BTreeSet<PathBuf>, limit: Option<Duration>) -> Vec<PathBuf> {
            let end = limit.and_then(|l| Instant::now().checked_add(l));
            loop {
                let Some((key, length)) = self.queue.next(end) else {
                    return Vec::new();
                };
                if key == WOKEN {
                    return Vec::new();
                }
                // It is ours again; that of a folder that was let go ends here.
                let said = self.said.remove(&key);
                let (Some(said), Some((path, _))) = (said, self.open.get(&key)) else {
                    continue;
                };
                let names = said.names(length);
                let named = |file: &Path| {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let same = |n: &String| n.to_lowercase() == name.to_lowercase();
                    names.as_ref().is_none_or(|n| n.iter().any(same))
                };
                let changed = |f: &&PathBuf| super::folder(f) == Some(path) && named(f);
                let changed = files.iter().filter(changed).cloned().collect();
                self.listen(key, said);
                return changed;
            }
        }

        /// How many folders the system may still write of.
        #[cfg(test)]
        pub fn busy(&self) -> usize {
            self.said.len()
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            for (_, (_, folder)) in self.open.drain() {
                let_go(folder);
            }
            let end = Instant::now() + LAST;
            while !self.said.is_empty() {
                let Some((key, _)) = self.queue.next(Some(end)) else {
                    break;
                };
                self.said.remove(&key);
            }
            // Better lost than written to when it is somebody else's.
            for (_, said) in self.said.drain() {
                Box::leak(said);
            }
        }
    }
}

/// Nobody hears anything here.
#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    use super::*;

    #[derive(Debug)]
    pub struct Queue;

    impl Queue {
        pub fn new() -> std::io::Result<Self> {
            Err(std::io::ErrorKind::Unsupported.into())
        }

        pub fn wake(&self) {}
    }

    #[derive(Debug)]
    pub struct Watch;

    impl Watch {
        pub fn new(_: Arc<Queue>) -> Self {
            Self
        }

        pub fn set(&mut self, _: &BTreeSet<PathBuf>) {}

        pub fn wait(&mut self, _: &BTreeSet<PathBuf>, _: Option<Duration>) -> Vec<PathBuf> {
            Vec::new()
        }
    }
}

#[cfg(all(test, any(target_os = "macos", windows)))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

    /// Every test here is in one of these: what waits for something that never
    /// comes fails then, and does not hold up the whole run.
    fn within(limit: Duration, test: impl FnOnce() + Send + 'static) {
        let (over, done) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            test();
            let _ = over.send(());
        });
        // (One that panics ends it too.)
        let done = done.recv_timeout(limit);
        assert_ne!(done, Err(mpsc::RecvTimeoutError::Timeout), "not over yet");
        if let Err(panic) = thread.join() {
            std::panic::resume_unwind(panic);
        }
    }

    /// All that is heard until nothing is for a while.
    fn heard(watch: &mut Watch) -> BTreeSet<PathBuf> {
        let mut all = BTreeSet::new();
        let mut end = Instant::now() + Duration::from_secs(1);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            let some = watch.wait(Some(left));
            if !some.is_empty() {
                end = Instant::now() + Duration::from_millis(100);
                all.extend(some);
            }
        }
        all
    }

    #[test]
    fn saved_files_are_heard_of_however_they_are_written() {
        within(Duration::from_secs(30), || {
            let dir = tempfile::tempdir().unwrap();
            let path = |name: &str| dir.path().join(name);
            let (art, late, other) = (path("art.ai"), path("late.ai"), path("other.ai"));
            for file in [&art, &other] {
                std::fs::write(file, "1").unwrap();
            }
            let (mut watch, waker) = Watch::new().unwrap();
            watch.set([art.clone(), late.clone(), PathBuf::from("no/whole/path.ai")]);
            // (What happened before is no news. macOS may still say it.)
            heard(&mut watch);
            // Another one put in its place, twice: what has the name then is
            // another file.
            for text in ["22", "333"] {
                std::fs::write(path("art.tmp"), text).unwrap();
                std::fs::rename(path("art.tmp"), &art).unwrap();
                assert!(heard(&mut watch).contains(&art), "{text}");
            }
            // Written into.
            std::fs::write(&art, "4444").unwrap();
            assert!(heard(&mut watch).contains(&art));
            // One that was not there.
            std::fs::write(&late, "1").unwrap();
            assert!(heard(&mut watch).contains(&late));
            // Nobody asked for this one.
            watch.set([other.clone()]);
            heard(&mut watch);
            std::fs::write(&art, "55555").unwrap();
            assert!(!heard(&mut watch).contains(&art));
            std::fs::write(&other, "22").unwrap();
            assert_eq!(heard(&mut watch), BTreeSet::from([other]));

            let started = Instant::now();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                waker.wake();
            });
            assert_eq!(watch.wait(None), Vec::<PathBuf>::new());
            assert!(started.elapsed() >= Duration::from_millis(30));
        });
    }

    /// A folder that is renamed, and one of its name made again.
    #[test]
    fn a_folder_that_is_another_one_is_heard_of() {
        within(Duration::from_secs(30), || {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("art");
            std::fs::create_dir(&folder).unwrap();
            let file = folder.join("a.ai");
            std::fs::write(&file, "1").unwrap();
            let (mut watch, _) = Watch::new().unwrap();
            watch.set([file.clone()]);
            std::fs::remove_file(&file).unwrap();
            assert!(heard(&mut watch).contains(&file));
            if cfg!(windows) {
                return;
            }
            std::fs::rename(&folder, dir.path().join("old")).unwrap();
            std::fs::create_dir(&folder).unwrap();
            heard(&mut watch);
            std::fs::write(&file, "2").unwrap();
            assert!(heard(&mut watch).contains(&file));
        });
    }

    /// Another folder again and again, as when footage is replaced, and in the
    /// end none: nobody waits for one that is let go.
    #[test]
    fn folders_are_let_go_at_once() {
        within(Duration::from_secs(10), || {
            let dir = tempfile::tempdir().unwrap();
            let files = ["a", "b", "c", "d"].map(|n| dir.path().join(n).join("art.ai"));
            for file in &files {
                std::fs::create_dir(folder(file).unwrap()).unwrap();
                std::fs::write(file, "1").unwrap();
            }
            let (mut watch, _) = Watch::new().unwrap();
            for i in 0..200 {
                let file = &files[i % files.len()];
                watch.set([file.clone()]);
                // Something was said of half of them.
                if i % 2 == 0 {
                    std::fs::write(file, i.to_string()).unwrap();
                }
            }
            let last = &files[files.len() - 1];
            std::fs::write(last, "2").unwrap();
            assert!(heard(&mut watch).contains(last));
            // All that the others had is given back.
            #[cfg(windows)]
            assert_eq!(watch.system.busy(), 1);
            let started = Instant::now();
            watch.set([]);
            drop(watch);
            assert!(started.elapsed() < Duration::from_secs(1));
        });
    }
}

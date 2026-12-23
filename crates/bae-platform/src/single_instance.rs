//! One GUI instance per user.
//!
//! Implemented with an OS advisory lock (`File::try_lock`: `flock` on Unix,
//! `LockFileEx` on Windows) on `<state dir>/<name>.lock`. The lock is released by
//! the OS when the process exits — including crashes — so stale locks cannot
//! happen. The owner's PID is written to a separate `<name>.pid` file because a
//! locked file is not readable by other processes on Windows.
//!
//! A later launch hands its paths to the running instance and exits
//! ([`forward`]; the running one listens with [`SingleInstance::serve`]): a
//! local socket `<state dir>/<name>.sock` on Unix, a named pipe for the
//! current session on Windows. Paths travel as the OS stores them (bytes on
//! Unix, UTF-16 on Windows), each followed by a 0.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Errors acquiring the instance lock.
#[derive(Debug, thiserror::Error)]
pub enum SingleInstanceError {
    /// Another process holds the lock.
    #[error("another instance is already running{}", pid.map(|p| format!(" (pid {p})")).unwrap_or_default())]
    AlreadyRunning {
        /// PID of the running instance, if known.
        pid: Option<u32>,
    },
    /// The lock file could not be created or locked.
    #[error("cannot create instance lock {path}: {source}")]
    Io {
        /// Lock file path.
        path: PathBuf,
        /// Underlying error.
        source: io::Error,
    },
}

/// Holds the instance lock until dropped.
#[derive(Debug)]
pub struct SingleInstance {
    _lock: File,
    lock_path: PathBuf,
    pid_path: PathBuf,
    /// Where later launches reach this one.
    channel: Channel,
    /// The thread [`Self::serve`] started.
    server: Option<Server>,
}

/// The thread handing later launches' paths over, and its stop flag.
#[derive(Debug)]
struct Server {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl SingleInstance {
    /// Acquires the lock `<dir>/<name>.lock`, creating `dir` if needed.
    pub fn acquire(dir: &Path, name: &str) -> Result<Self, SingleInstanceError> {
        let lock_path = dir.join(format!("{name}.lock"));
        let pid_path = dir.join(format!("{name}.pid"));
        let io_err = |source| SingleInstanceError::Io {
            path: lock_path.clone(),
            source,
        };
        std::fs::create_dir_all(dir).map_err(io_err)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(io_err)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                let pid = std::fs::read_to_string(&pid_path)
                    .ok()
                    .and_then(|s| s.trim().parse().ok());
                return Err(SingleInstanceError::AlreadyRunning { pid });
            }
            Err(std::fs::TryLockError::Error(source)) => return Err(io_err(source)),
        }
        // Best effort: the PID file is informational only.
        if let Ok(mut file) = File::create(&pid_path) {
            let _ = write!(file, "{}", std::process::id());
        }
        Ok(Self {
            _lock: lock,
            lock_path,
            pid_path,
            channel: Channel::new(dir, name),
            server: None,
        })
    }

    /// Hands every later launch's paths to `open` on a background thread
    /// (empty when it was started without any: bring the window forward),
    /// until the instance is dropped.
    pub fn serve(&mut self, open: impl Fn(Vec<PathBuf>) + Send + 'static) -> io::Result<()> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = self.channel.serve(Box::new(open), stop.clone())?;
        self.server = Some(Server { stop, thread });
        Ok(())
    }

    /// Path of the lock file.
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // No launch may reach an instance that is going away: the server
        // stops (a connection of its own wakes it; it may take a few
        // tries while it creates the next pipe) before the lock is released.
        if let Some(server) = self.server.take() {
            server.stop.store(true, Ordering::Release);
            while !server.thread.is_finished() {
                let _ = self.channel.send(&[]);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let _ = server.thread.join();
        }
        let _ = std::fs::remove_file(&self.pid_path);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.channel.0);
        // The lock itself is released when `_lock` is closed.
    }
}

/// Gives `paths` (absolute) to the instance running for `dir` and `name`,
/// which opens them and comes to the front.
pub fn forward(dir: &Path, name: &str, paths: &[PathBuf]) -> io::Result<()> {
    #[cfg(windows)]
    allow_foreground(dir, name);
    Channel::new(dir, name).send(&encode(paths))
}

type Open = Box<dyn Fn(Vec<PathBuf>) + Send>;

/// The running instance's address.
#[derive(Debug)]
struct Channel(
    /// Unix: the socket file. Windows: the pipe name.
    #[cfg(unix)]
    PathBuf,
    #[cfg(windows)] Vec<u16>,
);

#[cfg(unix)]
impl Channel {
    fn new(dir: &Path, name: &str) -> Self {
        Channel(dir.join(format!("{name}.sock")))
    }

    fn serve(&self, open: Open, stop: Arc<AtomicBool>) -> io::Result<std::thread::JoinHandle<()>> {
        use std::os::unix::net::UnixListener;
        // Left by an instance that crashed: this one holds the lock now.
        let _ = std::fs::remove_file(&self.0);
        let listener = UnixListener::bind(&self.0)?;
        std::thread::Builder::new()
            .name("bae-single-instance".into())
            .spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    let mut message = Vec::new();
                    if stream.read_to_end(&mut message).is_ok() {
                        open(decode(&message));
                    }
                }
            })
    }

    fn send(&self, message: &[u8]) -> io::Result<()> {
        std::os::unix::net::UnixStream::connect(&self.0)?.write_all(message)
    }
}

#[cfg(unix)]
fn encode(paths: &[PathBuf]) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt as _;
    paths
        .iter()
        .flat_map(|p| p.as_os_str().as_bytes().iter().copied().chain([0]))
        .collect()
}

#[cfg(unix)]
fn decode(message: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    message
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(std::ffi::OsStr::from_bytes(p)))
        .collect()
}

#[cfg(windows)]
impl Channel {
    /// A pipe per state folder (instances with their own `BAE_HOME` do not
    /// meet), in the session's namespace.
    fn new(dir: &Path, name: &str) -> Self {
        use std::os::windows::ffi::OsStrExt as _;
        // FNV-1a of the folder, case-insensitive like the file system.
        let hash = dir
            .as_os_str()
            .to_ascii_lowercase()
            .encode_wide()
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, c| {
                (h ^ u64::from(c)).wrapping_mul(0x0100_0000_01b3)
            });
        let pipe = format!(r"\\.\pipe\{name}-{hash:016x}");
        Channel(pipe.encode_utf16().chain([0]).collect())
    }

    fn serve(&self, open: Open, stop: Arc<AtomicBool>) -> io::Result<std::thread::JoinHandle<()>> {
        let pipe = self.0.clone();
        let first = create_pipe(&pipe)?;
        std::thread::Builder::new()
            .name("bae-single-instance".into())
            .spawn(move || {
                let mut next = first;
                loop {
                    let current = next;
                    let connected = connect_pipe(&current);
                    // Stopping: `current` closes here and no next pipe is
                    // made, so no launch reaches this instance any more.
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    // The next client finds a pipe while this one is read.
                    next = match create_pipe(&pipe) {
                        Ok(next) => next,
                        Err(error) => {
                            tracing::warn!("later launches cannot reach BAE any more: {error}");
                            return;
                        }
                    };
                    let mut message = Vec::new();
                    if connected && File::from(current).read_to_end(&mut message).is_ok() {
                        let wide: Vec<u16> = message
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|&c| u16::from_le_bytes(c))
                            .collect();
                        open(decode(&wide));
                    }
                }
            })
    }

    /// Connects and writes `message`. Every instance busy (the server is
    /// between two clients): waits for one, as named-pipe clients do. No
    /// instance at all: fails at once (nothing is running).
    fn send(&self, message: &[u8]) -> io::Result<()> {
        use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
        use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
        let name = String::from_utf16_lossy(&self.0[..self.0.len() - 1]);
        loop {
            match OpenOptions::new().write(true).open(&name) {
                Ok(mut pipe) => return pipe.write_all(message),
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    // SAFETY: a NUL-terminated pipe name.
                    if unsafe { WaitNamedPipeW(self.0.as_ptr(), 2000) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }
}

/// A new instance of the pipe, waiting for a client.
#[cfg(windows)]
fn create_pipe(pipe: &[u16]) -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::FromRawHandle as _;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_INBOUND;
    use windows_sys::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    // SAFETY: `pipe` is a NUL-terminated name; the default security gives the
    // current user write access, other users none.
    let handle = unsafe {
        CreateNamedPipeW(
            pipe.as_ptr(),
            PIPE_ACCESS_INBOUND,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            0,
            64 * 1024,
            0,
            std::ptr::null(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a valid handle this function owns.
    Ok(unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(handle) })
}

/// Waits for a client on `pipe`; `false` when the connection failed. A
/// client that connected before this call counts (`ERROR_PIPE_CONNECTED`),
/// also one that already wrote and closed (`ERROR_NO_DATA`: what it wrote
/// is still there to read).
#[cfg(windows)]
fn connect_pipe(pipe: &std::os::windows::io::OwnedHandle) -> bool {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Foundation::{ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GetLastError};
    use windows_sys::Win32::System::Pipes::ConnectNamedPipe;
    // SAFETY: a live pipe handle, synchronous (no OVERLAPPED).
    unsafe {
        ConnectNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut()) != 0
            || matches!(GetLastError(), ERROR_PIPE_CONNECTED | ERROR_NO_DATA)
    }
}

/// Lets the running instance take the foreground: Windows gives it only to
/// the process the user just started (this one).
#[cfg(windows)]
fn allow_foreground(dir: &Path, name: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    let pid = std::fs::read_to_string(dir.join(format!("{name}.pid")))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(pid) = pid {
        // SAFETY: plain call with a process id.
        unsafe { AllowSetForegroundWindow(pid) };
    }
}

#[cfg(windows)]
fn encode(paths: &[PathBuf]) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt as _;
    paths
        .iter()
        .flat_map(|p| p.as_os_str().encode_wide().chain([0]))
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn decode(message: &[u16]) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    message
        .split(|&c| c == 0)
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(std::ffi::OsString::from_wide(p)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_fails_until_released() {
        let dir = tempfile::tempdir().unwrap();
        let first = SingleInstance::acquire(dir.path(), "bae-test").unwrap();
        assert!(first.lock_path().exists());
        match SingleInstance::acquire(dir.path(), "bae-test") {
            Err(SingleInstanceError::AlreadyRunning { pid }) => {
                assert_eq!(pid, Some(std::process::id()));
            }
            other => panic!("expected AlreadyRunning, got {other:?}"),
        }
        drop(first);
        let again = SingleInstance::acquire(dir.path(), "bae-test");
        assert!(again.is_ok(), "{again:?}");
    }

    /// A later launch's paths (Chinese, spaces, none) reach the running
    /// instance in order.
    #[test]
    fn later_launches_forward_their_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut running = SingleInstance::acquire(dir.path(), "bae-test").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        running.serve(move |paths| tx.send(paths).unwrap()).unwrap();
        let paths = [dir.path().join("工程 一.bae"), dir.path().join("Film.aep")];
        forward(dir.path(), "bae-test", &paths).unwrap();
        let timeout = std::time::Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(timeout).unwrap(), paths);
        forward(dir.path(), "bae-test", &[]).unwrap();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), Vec::<PathBuf>::new());
        // Launches one right after another (quick double-clicks): none lost.
        for i in 0..20 {
            let path = [dir.path().join(format!("{i}.bae"))];
            forward(dir.path(), "bae-test", if i % 2 == 0 { &path } else { &[] }).unwrap();
        }
        for i in 0..20 {
            let want = if i % 2 == 0 {
                vec![dir.path().join(format!("{i}.bae"))]
            } else {
                Vec::new()
            };
            assert_eq!(rx.recv_timeout(timeout).unwrap(), want, "launch {i}");
        }
        drop(running);
        assert!(forward(dir.path(), "bae-test", &paths).is_err());
    }
}

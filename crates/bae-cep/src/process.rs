//! `cep.process`, and Node's `child_process` stand-in built on it: programs
//! a page starts, their output streamed back as it comes ([`Output`]), and
//! `execSync`'s blocking run ([`run`]).

use std::collections::HashMap;
use std::io::{self, Read as _, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

/// What a running program produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Stdout(String),
    Stderr(String),
    /// It ended, with this exit code (-1: killed by a signal).
    Quit(i32),
}

struct Running {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
}

/// The programs pages started, by process id.
#[derive(Default)]
pub struct Processes {
    running: Arc<Mutex<HashMap<u32, Running>>>,
}

impl Processes {
    /// Starts `args[0]` with the other arguments; `output` gets its process
    /// id with what it writes and its end (on reader threads). Returns the
    /// process id.
    pub fn create(
        &self,
        args: &[String],
        output: impl Fn(u32, Output) + Send + Sync + 'static,
    ) -> io::Result<u32> {
        let (program, rest) = args
            .split_first()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mut child = Command::new(program)
            .args(rest)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        let output = Arc::new(output);
        let readers: Vec<_> = [
            child
                .stdout
                .take()
                .map(|s| (Box::new(s) as Box<dyn io::Read + Send>, false)),
            child
                .stderr
                .take()
                .map(|s| (Box::new(s) as Box<dyn io::Read + Send>, true)),
        ]
        .into_iter()
        .flatten()
        .map(|(mut stream, error)| {
            let output = output.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    output(
                        pid,
                        if error {
                            Output::Stderr(text)
                        } else {
                            Output::Stdout(text)
                        },
                    );
                }
            })
        })
        .collect();
        let stdin = child.stdin.take();
        let child = Arc::new(Mutex::new(child));
        self.running.lock().unwrap().insert(
            pid,
            Running {
                child: child.clone(),
                stdin,
            },
        );
        let running = self.running.clone();
        std::thread::spawn(move || {
            for reader in readers {
                reader.join().unwrap();
            }
            let code = child
                .lock()
                .unwrap()
                .wait()
                .map_or(-1, |s| s.code().unwrap_or(-1));
            running.lock().unwrap().remove(&pid);
            output(pid, Output::Quit(code));
        });
        Ok(pid)
    }

    fn with<R>(&self, pid: u32, f: impl FnOnce(&mut Running) -> R) -> Option<R> {
        self.running.lock().unwrap().get_mut(&pid).map(f)
    }

    /// Whether process `pid` (started here) still runs.
    pub fn is_running(&self, pid: u32) -> bool {
        self.with(pid, |r| {
            r.child
                .lock()
                .unwrap()
                .try_wait()
                .is_ok_and(|status| status.is_none())
        })
        .unwrap_or(false)
    }

    /// Ends process `pid`; `false` when it is not running.
    pub fn terminate(&self, pid: u32) -> bool {
        self.with(pid, |r| r.child.lock().unwrap().kill().is_ok())
            .unwrap_or(false)
    }

    /// Writes `data` to process `pid`'s standard input.
    pub fn write_stdin(&self, pid: u32, data: &str) -> io::Result<()> {
        self.with(pid, |r| match &mut r.stdin {
            Some(stdin) => stdin.write_all(data.as_bytes()),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        })
        .unwrap_or_else(|| Err(io::Error::from(io::ErrorKind::NotFound)))
    }
}

/// Runs `command` in the system shell (`sh -c`, `cmd /C`) and waits:
/// Node's `execSync`. Exit code, standard output and error.
pub fn run(command: &str) -> io::Result<(i32, String, String)> {
    let output = if cfg!(windows) {
        Command::new("cmd").args(["/C", command]).output()?
    } else {
        Command::new("/bin/sh").args(["-c", command]).output()?
    };
    Ok((
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

/// The shell command line for `command` (Node's `exec` runs through it).
pub fn shell(command: &str) -> Vec<String> {
    if cfg!(windows) {
        vec!["cmd".into(), "/C".into(), command.into()]
    } else {
        vec!["/bin/sh".into(), "-c".into(), command.into()]
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn output_streams_back_and_the_end_is_told() {
        let processes = Processes::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let pid = processes
            .create(
                &shell("read line; echo got $line; echo oops >&2; exit 3"),
                move |_, o| {
                    let _ = tx.lock().unwrap().send(o);
                },
            )
            .unwrap();
        assert!(processes.is_running(pid));
        processes.write_stdin(pid, "hi\n").unwrap();
        let mut seen = Vec::new();
        while let Ok(o) = rx.recv_timeout(std::time::Duration::from_secs(5)) {
            let quit = matches!(o, Output::Quit(_));
            seen.push(o);
            if quit {
                break;
            }
        }
        assert!(
            seen.contains(&Output::Stdout("got hi\n".into())),
            "{seen:?}"
        );
        assert!(seen.contains(&Output::Stderr("oops\n".into())), "{seen:?}");
        assert_eq!(seen.last(), Some(&Output::Quit(3)));
        assert!(!processes.is_running(pid));
        assert_eq!(
            run("echo 你好").unwrap(),
            (0, "你好\n".into(), String::new())
        );
        assert!(processes.create(&[], |_, _| {}).is_err());
    }
}

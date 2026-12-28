//! `cep.process`, and Node's `child_process` stand-in built on it: programs
//! a page starts, their output streamed back as it comes ([`Output`]), and
//! `spawnSync`'s blocking run ([`run`]).

use std::collections::HashMap;
use std::io::{self, Read, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How a program is started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// The program and its arguments.
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// All of its environment; `None`: BAE's.
    pub env: Option<Vec<(String, String)>>,
    /// Windows: the arguments as they are written, with nothing quoted. `cmd /c` takes
    /// a command line only so.
    pub verbatim: bool,
    /// Its standard input, output and errors that nobody wants.
    pub ignore: [bool; 3],
}

impl Start {
    /// What a page asks for: `{args, cwd, env, verbatim, ignore}`.
    pub fn asked(asked: &Value) -> Self {
        let texts = |list: &Value| -> Vec<String> {
            let list = list.as_array().into_iter().flatten();
            list.filter_map(|v| v.as_str().map(str::to_owned)).collect()
        };
        let env = asked["env"].as_object().map(|vars| {
            vars.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        });
        Self {
            args: texts(&asked["args"]),
            cwd: asked["cwd"].as_str().map(PathBuf::from),
            env,
            verbatim: asked["verbatim"] == true,
            ignore: [0, 1, 2].map(|i| asked["ignore"][i] == true),
        }
    }

    fn spawn(&self) -> io::Result<Child> {
        let mut args = self.args.iter();
        let program = args.next().ok_or(io::ErrorKind::InvalidInput)?;
        let mut command = command(program);
        #[cfg(windows)]
        if self.verbatim {
            use std::os::windows::process::CommandExt as _;
            args.by_ref().for_each(|arg| {
                command.raw_arg(arg);
            });
        }
        command.args(args);
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        if let Some(env) = &self.env {
            command.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
        }
        let [stdin, stdout, stderr] = self.ignore.map(|ignore| match ignore {
            true => Stdio::null(),
            false => Stdio::piped(),
        });
        command.stdin(stdin).stdout(stdout).stderr(stderr).spawn()
    }
}

/// How a program ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// `None`: a signal ended it.
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

impl From<ExitStatus> for Ended {
    fn from(status: ExitStatus) -> Self {
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status);
        #[cfg(not(unix))]
        let signal = None;
        Self {
            code: status.code(),
            signal,
        }
    }
}

/// What a running program produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    /// It ended. `open`: a program it started goes on and has its streams;
    /// [`Output::Closed`] comes when nobody has.
    Quit {
        ended: Ended,
        open: bool,
    },
    Closed,
}

/// How long the last a program wrote may take to be read, once it ended.
const REST: Duration = Duration::from_millis(500);

/// Bytes that come in pieces, as text: a character that is not whole yet waits for the
/// rest of it.
#[derive(Debug, Default)]
pub struct Characters(Vec<u8>);

impl Characters {
    pub fn text(&mut self, bytes: &[u8]) -> String {
        self.0.extend_from_slice(bytes);
        let whole = match std::str::from_utf8(&self.0) {
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            _ => self.0.len(),
        };
        let rest = self.0.split_off(whole);
        String::from_utf8_lossy(&std::mem::replace(&mut self.0, rest)).into_owned()
    }
}

/// Starts `program` without the black window a program for the command line opens on Windows
/// when an app with none starts it: pages run some every few seconds. What such a program
/// writes goes to the page. Programs with windows of their own show them as ever.
fn command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

/// The streams `child` writes to: whether it is that of its errors, and the stream.
fn streams(child: &mut Child) -> Vec<(bool, Box<dyn Read + Send>)> {
    let out = child.stdout.take().map(|s| (false, Box::new(s) as _));
    let errors = child.stderr.take().map(|s| (true, Box::new(s) as _));
    out.into_iter().chain(errors).collect()
}

struct Running {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    /// Set when it ended.
    ended: Arc<(Mutex<bool>, Condvar)>,
}

/// The programs pages started, by process id.
#[derive(Default)]
pub struct Processes {
    running: Arc<Mutex<HashMap<u32, Running>>>,
}

impl Processes {
    /// Starts a program; `output` gets its process id with what it writes
    /// and its end (on reader threads). Returns the process id.
    pub fn create(
        &self,
        start: &Start,
        output: impl Fn(u32, Output) + Send + Sync + 'static,
    ) -> io::Result<u32> {
        let mut child = start.spawn()?;
        let pid = child.id();
        let output = Arc::new(output);
        let streams = streams(&mut child);
        let open = Arc::new((Mutex::new(streams.len()), Condvar::new()));
        for (errors, mut stream) in streams {
            let (output, open) = (output.clone(), open.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                while let Ok(n @ 1..) = stream.read(&mut buf) {
                    let bytes = buf[..n].to_vec();
                    output(
                        pid,
                        match errors {
                            true => Output::Stderr(bytes),
                            false => Output::Stdout(bytes),
                        },
                    );
                }
                *open.0.lock().unwrap() -= 1;
                open.1.notify_all();
            });
        }
        let stdin = child.stdin.take();
        let child = Arc::new(Mutex::new(child));
        let ended = Arc::new((Mutex::new(false), Condvar::new()));
        self.running.lock().unwrap().insert(
            pid,
            Running {
                child: child.clone(),
                stdin,
                ended: ended.clone(),
            },
        );
        let running = self.running.clone();
        std::thread::spawn(move || {
            let (open, closed) = &*open;
            // Most end with their streams. (Not `wait`: holding the child would keep others
            // from ending it.)
            let how = loop {
                match child.lock().unwrap().try_wait() {
                    Ok(None) => {}
                    Ok(Some(status)) => break status.into(),
                    Err(_) => break Ended::default(),
                }
                let open = open.lock().unwrap();
                match *open {
                    0 => {
                        drop(open);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    _ => drop(
                        closed
                            .wait_timeout(open, Duration::from_millis(50))
                            .unwrap(),
                    ),
                }
            };
            let left = open.lock().unwrap();
            let left = closed.wait_timeout_while(left, REST, |n| *n > 0).unwrap();
            let still = *left.0 > 0;
            drop(left);
            running.lock().unwrap().remove(&pid);
            *ended.0.lock().unwrap() = true;
            ended.1.notify_all();
            output(
                pid,
                Output::Quit {
                    ended: how,
                    open: still,
                },
            );
            if still {
                drop(closed.wait_while(open.lock().unwrap(), |n| *n > 0).unwrap());
                output(pid, Output::Closed);
            }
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

    /// Waits until process `pid` ended (`cep.process.waitfor`); at once when
    /// it is not running.
    pub fn wait(&self, pid: u32) {
        if let Some(ended) = self.with(pid, |r| r.ended.clone()) {
            let (done, signal) = &*ended;
            let _done = signal
                .wait_while(done.lock().unwrap(), |done| !*done)
                .unwrap();
        }
    }

    /// Writes `data` to process `pid`'s standard input.
    pub fn write_stdin(&self, pid: u32, data: &[u8]) -> io::Result<()> {
        self.with(pid, |r| match &mut r.stdin {
            Some(stdin) => stdin.write_all(data),
            None => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        })
        .unwrap_or_else(|| Err(io::Error::from(io::ErrorKind::NotFound)))
    }

    /// Nothing more comes: many programs begin only then.
    pub fn end_stdin(&self, pid: u32) {
        self.with(pid, |r| r.stdin = None);
    }
}

/// What a program that was waited for wrote, and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub pid: u32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub ended: Ended,
    /// It was ended: it took longer than allowed.
    pub late: bool,
}

/// Runs a program with `input` and waits for it, `limit` at most.
pub fn run(start: &Start, input: Vec<u8>, limit: Option<Duration>) -> io::Result<Ran> {
    let mut child = start.spawn()?;
    let mut ran = Ran {
        pid: child.id(),
        ..Ran::default()
    };
    if let Some(mut stdin) = child.stdin.take() {
        // (It may write before it read everything, or read nothing.)
        std::thread::spawn(move || stdin.write_all(&input));
    }
    let read = Arc::new(Mutex::new([Vec::new(), Vec::new()]));
    let readers: Vec<_> = streams(&mut child)
        .into_iter()
        .map(|(errors, mut stream)| {
            let read = read.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 16384];
                while let Ok(n @ 1..) = stream.read(&mut buf) {
                    read.lock().unwrap()[usize::from(errors)].extend_from_slice(&buf[..n]);
                }
            })
        })
        .collect();
    let until = limit.map(|limit| Instant::now() + limit);
    let status = match until {
        None => child.wait()?,
        Some(until) => loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= until {
                ran.late = true;
                child.kill()?;
                break child.wait()?;
            }
            std::thread::sleep(Duration::from_millis(2));
        },
    };
    // (One that was stopped may have started another that goes on and has its streams.)
    let until = ran.late.then(|| Instant::now() + REST);
    for reader in readers {
        while until.is_some_and(|until| !reader.is_finished() && Instant::now() < until) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if until.is_none() || reader.is_finished() {
            reader.join().unwrap();
        }
    }
    [ran.stdout, ran.stderr] = std::mem::take(&mut *read.lock().unwrap());
    ran.ended = status.into();
    Ok(ran)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_in_two_pieces_stays_whole() {
        let mut text = Characters::default();
        let bytes = "a好b".as_bytes();
        assert_eq!(text.text(&bytes[..2]), "a");
        assert_eq!(text.text(&bytes[2..]), "好b");
        assert_eq!(text.text(b"\xff."), "\u{fffd}.");
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;

    fn shell(command: &str) -> Start {
        Start {
            args: ["/bin/sh", "-c", command].map(str::to_owned).to_vec(),
            ..Start::default()
        }
    }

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
        processes.write_stdin(pid, b"hi\n").unwrap();
        let mut seen = Vec::new();
        while let Ok(o) = rx.recv_timeout(Duration::from_secs(5)) {
            let quit = matches!(o, Output::Quit { .. });
            seen.push(o);
            if quit {
                break;
            }
        }
        assert!(
            seen.contains(&Output::Stdout(b"got hi\n".to_vec())),
            "{seen:?}"
        );
        assert!(
            seen.contains(&Output::Stderr(b"oops\n".to_vec())),
            "{seen:?}"
        );
        let ended = Ended {
            code: Some(3),
            signal: None,
        };
        assert_eq!(seen.last(), Some(&Output::Quit { ended, open: false }));
        assert!(!processes.is_running(pid));
        processes.wait(pid);
        let slow = processes.create(&shell("sleep 0.2"), |_, _| {}).unwrap();
        processes.wait(slow);
        assert!(!processes.is_running(slow));
        assert!(processes.create(&Start::default(), |_, _| {}).is_err());
    }

    /// A program that leaves another behind, with its streams, has ended all the same.
    #[test]
    fn what_a_program_leaves_behind_does_not_hold_up_its_end() {
        let processes = Processes::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let leaves = shell("echo here; sleep 3 & exit 5");
        let began = Instant::now();
        let tell = move |_, o| {
            let _ = tx.lock().unwrap().send(o);
        };
        processes.create(&leaves, tell).unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(next(), Output::Stdout(b"here\n".to_vec()));
        let ended = Ended {
            code: Some(5),
            signal: None,
        };
        assert_eq!(next(), Output::Quit { ended, open: true });
        assert!(began.elapsed() < Duration::from_millis(2500));
        assert_eq!(next(), Output::Closed);
        // And one that is stopped is not waited for longer.
        let began = Instant::now();
        let limit = Some(Duration::from_millis(100));
        let ran = run(&shell("echo here; sleep 4; true"), vec![], limit).unwrap();
        assert!(ran.late && ran.stdout == b"here\n");
        assert!(began.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_program_that_reads_to_the_end_gets_one() {
        let processes = Processes::default();
        let pid = processes.create(&shell("cat"), |_, _| {}).unwrap();
        processes.write_stdin(pid, b"x").unwrap();
        processes.end_stdin(pid);
        processes.wait(pid);
        assert!(processes.write_stdin(pid, b"x").is_err());
        // One whose streams nobody wants can be ended too.
        let quiet = Start {
            ignore: [true; 3],
            ..shell("sleep 60")
        };
        let pid = processes.create(&quiet, |_, _| {}).unwrap();
        assert!(processes.terminate(pid));
        processes.wait(pid);
    }

    #[test]
    fn a_run_has_its_folder_environment_input_and_limit() {
        let folder = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let start = Start {
            cwd: Some(folder.clone()),
            env: Some(vec![("WHO".into(), "你好".into())]),
            ..shell("pwd; echo $WHO$HOME; cat; exit 4")
        };
        let ran = run(&start, b"in\0put".to_vec(), None).unwrap();
        let mut wanted = format!("{}\n你好\n", folder.display()).into_bytes();
        wanted.extend(b"in\0put");
        assert_eq!(ran.stdout, wanted);
        assert_eq!((ran.ended.code, ran.late), (Some(4), false));
        let ran = run(
            &shell("exec sleep 60"),
            vec![],
            Some(Duration::from_millis(50)),
        )
        .unwrap();
        assert_eq!(
            (ran.ended.code, ran.ended.signal, ran.late),
            (None, Some(9), true)
        );
        let missing = Start {
            args: vec!["/no/such/program".into()],
            ..Start::default()
        };
        let error = run(&missing, vec![], None).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn what_a_page_asks_for() {
        let start = Start::asked(&serde_json::json!({
            "args": ["a", "b"], "cwd": "/x", "env": {"K": "v", "N": 1}, "ignore": [true, false]
        }));
        assert_eq!(start.args, ["a", "b"]);
        assert_eq!(start.env, Some(vec![("K".into(), "v".into())]));
        assert_eq!(start.ignore, [true, false, false]);
        assert!(!start.verbatim);
    }
}

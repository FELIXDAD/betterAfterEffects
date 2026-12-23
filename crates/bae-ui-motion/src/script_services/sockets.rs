//! ExtendScript Socket clients for local companion applications.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bae_script::RunScope;
use serde_json::{Value, json};

use super::Result;

/// Open at once, all scripts together.
const MOST: usize = 64;
/// A connection to this computer that is accepted or refused is so at once.
const CONNECT_NOW: Duration = Duration::from_millis(20);
/// How long a call waits before it looks whether its client was closed: on
/// Windows closing one does not wake the thread that waits on it.
const LOOK: Duration = Duration::from_millis(100);

#[derive(Clone, Default)]
pub(super) struct Clients(Arc<Mutex<Table>>);

#[derive(Default)]
struct Table {
    next: u64,
    open: BTreeMap<u64, Arc<Client>>,
    /// The scopes that close their clients when they end.
    scopes: BTreeSet<u64>,
}

struct Client {
    scope: u64,
    /// Once connected.
    stream: OnceLock<TcpStream>,
    io: Mutex<Buffers>,
    closed: AtomicBool,
}

#[derive(Default)]
struct Buffers {
    /// Received and not read by the script: a line that has no end yet.
    input: Vec<u8>,
    /// Written by the script and not sent.
    output: Vec<u8>,
    ended: bool,
}

/// How long an operation may take.
#[derive(Clone, Copy)]
enum Wait {
    /// Not at all: what is not done is left for a later call.
    No,
    Until(Instant),
}

impl Wait {
    fn is_over(self) -> bool {
        match self {
            Wait::No => true,
            Wait::Until(until) => Instant::now() >= until,
        }
    }
}

fn text(error: std::io::Error) -> String {
    error.to_string()
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

impl Clients {
    /// Runs `op`. With `args.now` it does not wait: `{"waits": true}` (and a new
    /// client's `id`) says that the same call without `now`, on another thread,
    /// has to. `scope`: the script; its clients are closed when it ends.
    pub fn call(&self, scope: Option<&RunScope>, op: &str, args: &Value) -> Result<Value> {
        let millis = args["timeout"].as_u64().ok_or("invalid timeout")?;
        let timeout = Duration::from_millis(millis.clamp(1, 30000));
        let now = args["now"] == true;
        let wait = match now {
            true => Wait::No,
            false => Wait::Until(Instant::now() + timeout),
        };
        if op == "socketOpen" {
            let timeout = if now {
                timeout.min(CONNECT_NOW)
            } else {
                timeout
            };
            return self.open(scope, args, timeout, now);
        }
        let id = args["id"].as_u64().ok_or("missing socket")?;
        if op == "socketClose" {
            return Ok(self.close(id).into());
        }
        let client = self.client(id).ok_or("socket is closed")?;
        let binary = args["binary"] == true;
        let done = if op == "socketWrite" {
            let data = match args["text"].as_str() {
                None => Vec::new(),
                Some(text) if binary => text.chars().map(|c| c as u8).collect(),
                Some(text) => text.as_bytes().to_vec(),
            };
            client.write(&data, wait)?.then_some(Value::Bool(true))
        } else {
            let limit = args["limit"].as_u64().ok_or("invalid read length")?;
            let limit = limit.min(1024 * 1024) as usize;
            client.read(limit, args["line"] == true, binary, wait)?
        };
        Ok(done.unwrap_or_else(|| json!({"waits": true})))
    }

    fn client(&self, id: u64) -> Option<Arc<Client>> {
        self.0.lock().unwrap().open.get(&id).cloned()
    }

    /// Connects a new client, or the one `args.id` that is still to be.
    fn open(
        &self,
        scope: Option<&RunScope>,
        args: &Value,
        timeout: Duration,
        now: bool,
    ) -> Result<Value> {
        let address = args["address"].as_str().ok_or("missing address")?;
        let address: SocketAddr = address
            .replacen("localhost:", "127.0.0.1:", 1)
            .parse()
            .map_err(|_| "expected a local address and port")?;
        if !address.ip().is_loopback() {
            return Err("only loopback connections are supported".into());
        }
        let id = match args["id"].as_u64() {
            Some(id) => id,
            None => self.add(scope.ok_or("no script")?)?,
        };
        let client = self.client(id).ok_or("socket is closed")?;
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => {
                let _ = client.stream.set(stream);
                Ok(id.into())
            }
            Err(error) if now && is_timeout(&error) => Ok(json!({"waits": true, "id": id})),
            Err(error) => {
                self.close(id);
                Err(text(error))
            }
        }
    }

    fn add(&self, scope: &RunScope) -> Result<u64> {
        let mut table = self.0.lock().unwrap();
        if table.open.len() >= MOST {
            return Err("too many open sockets".into());
        }
        table.next += 1;
        let id = table.next;
        let scope_id = scope.id();
        table.open.insert(
            id,
            Arc::new(Client {
                scope: scope_id,
                stream: OnceLock::new(),
                io: Mutex::default(),
                closed: AtomicBool::new(false),
            }),
        );
        if table.scopes.insert(scope_id) {
            let clients = Arc::downgrade(&self.0);
            scope.on_end(move || {
                if let Some(clients) = clients.upgrade() {
                    Clients(clients).end(scope_id);
                }
            });
        }
        Ok(id)
    }

    fn close(&self, id: u64) -> bool {
        let client = self.0.lock().unwrap().open.remove(&id);
        client.is_some_and(|client| client.shut_down())
    }

    fn end(&self, scope: u64) {
        let mut table = self.0.lock().unwrap();
        table.scopes.remove(&scope);
        table.open.retain(|_, client| {
            let stays = client.scope != scope;
            if !stays {
                client.shut_down();
            }
            stays
        });
    }
}

impl Client {
    /// Also ends a call that waits on another thread.
    fn shut_down(&self) -> bool {
        self.closed.store(true, Ordering::Release);
        self.stream
            .get()
            .is_some_and(|stream| stream.shutdown(Shutdown::Both).is_ok())
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn stream(&self) -> Result<&TcpStream> {
        self.stream
            .get()
            .ok_or_else(|| "socket is closed".to_owned())
    }

    /// Receives what there is; with a `wait` until some comes, but [`LOOK`] at
    /// most.
    fn receive(mut stream: &TcpStream, chunk: &mut [u8], wait: Wait) -> std::io::Result<usize> {
        stream.set_nonblocking(matches!(wait, Wait::No))?;
        if let Wait::Until(until) = wait {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            stream.set_read_timeout(Some(left.min(LOOK)))?;
            // A receive that times out may lose bytes on Windows, a look not.
            stream.peek(&mut [0])?;
        }
        stream.read(chunk)
    }

    /// Whether everything is sent.
    fn write(&self, data: &[u8], wait: Wait) -> Result<bool> {
        let mut stream = self.stream()?;
        let mut io = self.io.lock().unwrap();
        io.output.extend_from_slice(data);
        // Without waiting: how much of a send that times out was sent is not
        // known on Windows.
        stream.set_nonblocking(true).map_err(text)?;
        while !io.output.is_empty() {
            match stream.write(&io.output) {
                Ok(n) => drop(io.output.drain(..n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if is_timeout(&e) && matches!(wait, Wait::No) => return Ok(false),
                Err(e) if is_timeout(&e) && !wait.is_over() && !self.is_closed() => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(e) => {
                    io.output.clear();
                    return Err(text(e));
                }
            }
        }
        Ok(true)
    }

    /// What was received, at most `limit` bytes, up to the end of a `line`.
    /// `None`: nothing yet. What is not returned, for a timeout too, comes with
    /// the next call.
    fn read(&self, limit: usize, line: bool, binary: bool, wait: Wait) -> Result<Option<Value>> {
        let stream = self.stream()?;
        let mut io = self.io.lock().unwrap();
        let mut chunk = [0; 16 * 1024];
        loop {
            let have = io.input.len().min(limit);
            let end = io.input[..have].iter().position(|b| *b == b'\n');
            let mut take = match line {
                true => end.map(|at| at + 1).or((have == limit).then_some(have)),
                false => (have > 0 || limit == 0).then_some(have),
            };
            if io.ended {
                take = take.or(Some(have));
            }
            if let Some(mut n) = take {
                if !binary && let Err(e) = std::str::from_utf8(&io.input[..n]) {
                    if e.error_len().is_some() || io.ended || line {
                        io.input.drain(..n);
                        return Err(e.to_string());
                    }
                    // The rest of the last character is still to come, or is
                    // beyond the limit: one is always read.
                    n = e.valid_up_to();
                    if n == 0 && have == limit {
                        n = (have + 1..=io.input.len().min(have + 3))
                            .find(|n| std::str::from_utf8(&io.input[..*n]).is_ok())
                            .unwrap_or(0);
                    }
                }
                if n > 0 || io.ended || limit == 0 {
                    let data: Vec<u8> = io.input.drain(..n).collect();
                    let eof = limit > 0 && n == 0;
                    let text = match binary {
                        true => data.into_iter().map(char::from).collect(),
                        false => String::from_utf8(data).map_err(|e| e.to_string())?,
                    };
                    return Ok(Some(json!({"text": text, "eof": eof})));
                }
            }
            match Self::receive(stream, &mut chunk, wait) {
                Ok(0) => io.ended = true,
                Err(_) if self.is_closed() => io.ended = true,
                Ok(n) => io.input.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if is_timeout(&e) && matches!(wait, Wait::No) => return Ok(None),
                Err(e) if is_timeout(&e) && !wait.is_over() => {}
                Err(e) => return Err(text(e)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    struct Script {
        clients: Clients,
        scope: RunScope,
        listener: TcpListener,
        args: Value,
    }

    impl Script {
        fn new() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap().to_string();
            Script {
                clients: Clients::default(),
                scope: RunScope::default(),
                listener,
                args: json!({"address": address, "timeout": 2000, "limit": 64}),
            }
        }

        fn call(&self, op: &str, more: Value) -> Result<Value> {
            let mut args = self.args.clone();
            for (key, value) in more.as_object().unwrap() {
                args[key] = value.clone();
            }
            self.clients.call(Some(&self.scope), op, &args)
        }

        /// Connects; the script's calls are to this client from now on.
        fn connect(&mut self) -> TcpStream {
            self.args["id"] = Value::Null;
            self.args["id"] = self.call("socketOpen", json!({})).unwrap();
            self.listener.accept().unwrap().0
        }

        fn open(&self) -> usize {
            self.clients.0.lock().unwrap().open.len()
        }
    }

    #[test]
    fn local_client_keeps_bytes_after_a_line_and_closes() {
        let mut script = Script::new();
        let mut peer = script.connect();
        peer.write_all(b"ok\r\n\x80\xff").unwrap();
        let read = |more| script.call("socketRead", more);
        assert_eq!(read(json!({"line": true})).unwrap()["text"], "ok\r\n");
        assert_eq!(read(json!({"binary": true})).unwrap()["text"], "\u{0080}ÿ");
        script.call("socketWrite", json!({"text": "test"})).unwrap();
        let mut bytes = [0; 4];
        peer.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"test");
        assert_eq!(script.call("socketClose", json!({})).unwrap(), true);
        assert!(read(json!({})).is_err());
        let elsewhere = json!({"address": "192.0.2.1:80", "id": null});
        assert!(script.call("socketOpen", elsewhere).is_err());
    }

    /// A line that is not all there when the time is up is not lost, nor is
    /// half of a character.
    #[test]
    fn what_came_before_a_timeout_is_read_later() {
        let mut script = Script::new();
        let mut peer = script.connect();
        let read = |more| script.call("socketRead", more);
        peer.write_all("status: 准备".as_bytes()).unwrap();
        assert!(read(json!({"line": true, "timeout": 60})).is_err());
        peer.write_all("好了\nnext \u{7f8e}".as_bytes()).unwrap();
        assert_eq!(
            read(json!({"line": true})).unwrap()["text"],
            "status: 准备好了\n"
        );
        assert_eq!(read(json!({"limit": 6})).unwrap()["text"], "next ");
        peer.write_all(b"\xe6\x9c").unwrap();
        assert_eq!(read(json!({})).unwrap()["text"], "\u{7f8e}");
        assert!(read(json!({"timeout": 60})).is_err());
        peer.write_all(b"\xaf").unwrap();
        // One character, whatever the limit.
        assert_eq!(read(json!({"limit": 1})).unwrap()["text"], "\u{672f}");
        drop(peer);
        assert_eq!(read(json!({})).unwrap(), json!({"text": "", "eof": true}));
    }

    /// `now` never waits; another thread then does. What was left to send is
    /// sent once.
    #[test]
    fn a_call_that_would_wait_says_so() {
        let mut script = Script::new();
        let mut peer = script.connect();
        let now = |op, more| script.call(op, more).unwrap();
        let waits = json!({"waits": true});
        assert_eq!(now("socketRead", json!({"now": true})), waits);
        assert_eq!(now("socketRead", json!({"now": true, "line": true})), waits);
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| now("socketRead", json!({"line": true})));
            std::thread::sleep(Duration::from_millis(50));
            assert!(!waiting.is_finished());
            peer.write_all(b"hello\n").unwrap();
            assert_eq!(waiting.join().unwrap()["text"], "hello\n");
        });
        // More than the system takes: Windows takes the first ten million
        // bytes whole, and no more until some are read.
        let mut large = "0123456789".repeat(1 << 20);
        let write = json!({"now": true, "text": large});
        let mut times = 1;
        while now("socketWrite", write.clone()) != waits {
            times += 1;
            assert!(times < 10, "all of it was taken");
        }
        large = large.repeat(times);
        std::thread::scope(|scope| {
            let sending = scope.spawn(|| now("socketWrite", json!({})));
            let mut got = vec![0; large.len()];
            peer.read_exact(&mut got).unwrap();
            assert_eq!(sending.join().unwrap(), true);
            assert_eq!(got, large.as_bytes());
        });
    }

    /// What a script leaves open is closed when it ends, also while a call
    /// waits; other scripts' clients stay.
    #[test]
    fn a_scripts_clients_end_with_it() {
        let mut script = Script::new();
        let mut peers: Vec<_> = (0..MOST - 1).map(|_| script.connect()).collect();
        let other = RunScope::default();
        let stays = json!({"address": script.args["address"], "timeout": 2000});
        script
            .clients
            .call(Some(&other), "socketOpen", &stays)
            .unwrap();
        let full = script.call("socketOpen", json!({"id": null}));
        assert_eq!(full.unwrap_err(), "too many open sockets");
        let (clients, args) = (script.clients.clone(), script.args.clone());
        let waiting = std::thread::spawn(move || clients.call(None, "socketRead", &args));
        std::thread::sleep(Duration::from_millis(50));
        script.scope = RunScope::default();
        assert_eq!(waiting.join().unwrap().unwrap()["eof"], true);
        assert_eq!(script.open(), 1);
        assert_eq!(peers[0].read(&mut [0; 4]).unwrap(), 0, "the peer hears it");
        script.connect();
        drop(other);
        assert_eq!(script.open(), 1);
    }
}

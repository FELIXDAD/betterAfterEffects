//! The desktop's low-latency path. The regular scan still owns discovery,
//! repairs and the folder's version. Tail already validated handles between
//! scans. A compacted log is a new file; the next scan supplies its handle.
//! No tail ever acknowledges data, creates files or advances the scan cursor.
use super::*;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

type Wake = Arc<dyn Fn() + Send + Sync>;
type Input = Result<Message, SyncError>;

pub(crate) struct Front {
    incoming: Receiver<Input>,
    presence: Option<Sender<Publish>>,
    latest: Arc<Mutex<Option<Message>>>,
}

impl Front {
    pub(crate) fn send(&self, msg: Message) -> Result<(), SyncError> {
        if let Some(tx) = &self.presence
            && self.latest.lock().unwrap().replace(msg).is_none()
        {
            tx.send(Publish::State).map_err(|_| SyncError::Closed)?;
        }
        Ok(())
    }

    pub(crate) fn recv(&self) -> Option<Input> {
        self.incoming.try_recv().ok()
    }
}

#[derive(Clone)]
struct Sink(Sender<Input>, Wake, Arc<Mutex<Option<Instant>>>);

impl Sink {
    fn send(&self, msg: Input) {
        if matches!(msg, Ok(Message::Updates { .. } | Message::Snapshot { .. })) {
            *self.2.lock().unwrap() = Some(Instant::now());
        }
        if self.0.send(msg).is_ok() {
            (self.1)();
        }
    }
}

struct Tail {
    file: File,
    offset: u64,
    changed: Instant,
    due: Instant,
}

enum Watch {
    Log(PathBuf, Tail),
    Presence(PathBuf, u64),
    Stop,
}

enum Publish {
    State,
    Logs(Vec<DocKey>),
    Stop,
}

/// Dropped before the client's lock. A previous link must never publish
/// over the next one's heartbeat, even on a reconnect during a stalled write.
pub(super) struct Live {
    log: Sender<Watch>,
    peers: Sender<Watch>,
    publish: Option<Sender<Publish>>,
    workers: Vec<JoinHandle<()>>,
    pub(super) wrote: Option<Instant>,
    active: Arc<Mutex<Option<Instant>>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.log.send(Watch::Stop);
        let _ = self.peers.send(Watch::Stop);
        if let Some(tx) = &self.publish {
            let _ = tx.send(Publish::Stop);
        }
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

impl DirTransport {
    pub(crate) fn start_live(&mut self, wake: Wake) -> io::Result<Front> {
        let (tx, incoming) = mpsc::channel();
        let active = Arc::default();
        let sink = Sink(tx, wake, Arc::clone(&active));
        let (log, logs) = mpsc::channel();
        let (peers, subscriptions) = mpsc::channel();
        let mut live = Live {
            log,
            peers,
            publish: None,
            workers: Vec::new(),
            wrote: None,
            active,
        };
        let follow = sink.clone();
        live.workers
            .push(spawn("bae-log-tail", move || tails(logs, follow))?);
        let receive = sink.clone();
        let scan = self.wake.clone();
        live.workers.push(spawn("bae-peer-read", move || {
            peers_read(subscriptions, receive, scan)
        })?);
        let latest = Arc::default();
        if !self.is_read_only() {
            let (tx, rx) = mpsc::channel();
            let writer = Writer {
                root: self.root.clone(),
                client: self.client.clone(),
                limit: self.record_limit(),
                sink,
                published: Arc::default(),
            };
            let pending = Arc::clone(&latest);
            let pointer = writer.clone();
            let (move_tx, move_rx) = mpsc::channel();
            live.workers
                .push(spawn("bae-pointer", move || pointer.moves(move_rx))?);
            live.workers.push(spawn("bae-presence", move || {
                writer.run(rx, move_tx, pending)
            })?);
            live.publish = Some(tx);
        }
        let presence = live.publish.clone();
        self.live = Some(live);
        Ok(Front {
            incoming,
            presence,
            latest,
        })
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).spawn(f)
}

impl Live {
    pub(super) fn busy(&self, now: Instant) -> bool {
        [self.wrote, *self.active.lock().unwrap()]
            .iter()
            .flatten()
            .any(|t| now.saturating_duration_since(*t) < Duration::from_millis(360))
    }
    pub(super) fn log(&self, path: &Path, file: File, offset: u64) {
        let now = Instant::now();
        let _ = self.log.send(Watch::Log(
            path.to_owned(),
            Tail {
                file,
                offset,
                changed: now,
                due: now,
            },
        ));
    }
    pub(super) fn peer(&self, path: &Path, seq: u64) {
        let _ = self.peers.send(Watch::Presence(path.to_owned(), seq));
    }
    pub(super) fn announce(&self, logs: impl Iterator<Item = DocKey>) {
        if let Some(tx) = &self.publish {
            let _ = tx.send(Publish::Logs(logs.collect()));
        }
    }
}

/// An append does not change the generation. A single bounded, uncached
/// read per turn is enough. Stop at a torn tail, or leave a large record
/// to the authoritative reader. Bound open handles even after a long day.
fn tails(rx: Receiver<Watch>, sink: Sink) {
    let mut files = BTreeMap::<PathBuf, Tail>::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        let next = files
            .values()
            .map(|f| f.due)
            .min()
            .map_or(Duration::from_secs(60), |due| {
                due.saturating_duration_since(Instant::now())
            });
        match rx.recv_timeout(next) {
            Ok(Watch::Log(path, tail)) => {
                if files.len() >= 8
                    && !files.contains_key(&path)
                    && let Some(old) = files
                        .iter()
                        .min_by_key(|(_, t)| t.changed)
                        .map(|(p, _)| p.clone())
                {
                    files.remove(&old);
                }
                files.insert(path, tail);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        files.retain(|_, t| {
            let now = Instant::now();
            if t.due > now {
                return true;
            }
            let Ok(n) = t
                .file
                .seek(SeekFrom::Start(t.offset))
                .and_then(|_| t.file.read(&mut buf))
            else {
                return false;
            };
            let (records, used) = parse_records(&buf[..n]);
            if used == 0 && n == buf.len() {
                return false;
            }
            t.offset += used as u64;
            for r in records {
                if let Ok(msg @ (Message::Updates { .. } | Message::Snapshot { .. })) =
                    Message::decode(r)
                {
                    t.changed = now;
                    sink.send(Ok(msg));
                }
            }
            let idle = t.changed.elapsed();
            t.due = now
                + if idle < Duration::from_secs(1) {
                    Duration::from_millis(75)
                } else {
                    Duration::from_millis(240)
                };
            idle < Duration::from_secs(5)
        });
    }
}

// Presence and pointer motion do not make the log reader wait. A peer's
// heartbeat in the ordinary scan renews this short subscription.
fn peers_read(rx: Receiver<Watch>, sink: Sink, scan: Arc<AtomicBool>) {
    let mut peers = BTreeMap::<PathBuf, (u64, Instant, Instant, bool)>::new();
    loop {
        let next = peers
            .values()
            .map(|p| p.1)
            .min()
            .map_or(Duration::from_secs(60), |due| {
                due.saturating_duration_since(Instant::now())
            });
        match rx.recv_timeout(next) {
            Ok(Watch::Presence(path, seq)) => {
                let now = Instant::now();
                peers
                    .entry(path)
                    .or_insert((seq, now + Duration::from_millis(90), now, false));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        peers.retain(|path, (seq, due, last, moving)| {
            let now = Instant::now();
            if *due > now {
                return true;
            }
            let Ok(bytes) = fs::read(path) else {
                return false;
            };

            if let Some(msg @ Message::Presence { .. }) = parse_records(&bytes)
                .0
                .first()
                .and_then(|p| Message::decode(p).ok())
                && let Message::Presence {
                    seq: new, state, ..
                } = &msg
                && new > seq
            {
                *seq = *new;
                *last = now;
                let was_moving = *moving;
                *moving = state
                    .as_ref()
                    .and_then(|b| serde_json::from_slice::<crate::PresenceState>(b).ok())
                    .is_some_and(|s| s.extra.contains_key("preview"));
                if *moving {
                    *sink.2.lock().unwrap() = Some(now);
                } else if was_moving {
                    // The durable final value follows the last preview. Ask
                    // for a scan even if this was the peer's first edit.
                    scan.store(true, Ordering::Relaxed);
                }
                sink.send(Ok(msg));
            }
            *due = now
                + Duration::from_millis(
                    if *moving && last.elapsed() < Duration::from_millis(350) {
                        75
                    } else if last.elapsed() < Duration::from_secs(1) {
                        160
                    } else {
                        450
                    },
                );
            last.elapsed() < Duration::from_secs(3)
        });
    }
}

#[derive(Clone)]
struct Writer {
    root: PathBuf,
    client: ClientId,
    limit: usize,
    sink: Sink,
    published: Arc<Mutex<u64>>,
}

impl Writer {
    // Pointer-only samples are replaceable. Selection, leave and log
    // announcements bypass that queue. Both use the same atomic file for
    // compatibility: an older, slow write cannot replace a newer one.
    fn run(
        self,
        rx: Receiver<Publish>,
        motion: Sender<(u64, Vec<u8>)>,
        pending: Arc<Mutex<Option<Message>>>,
    ) {
        let mut latest = None;
        let mut previous = None;
        let mut logs = Vec::new();
        let mut order = 0;
        while let Ok(first) = rx.recv() {
            let mut stop = false;
            let mut urgent = false;
            let mut dirty = false;
            for item in std::iter::once(first).chain(rx.try_iter()) {
                match item {
                    Publish::State => {
                        latest = pending.lock().unwrap().take();
                        dirty = true;
                    }
                    Publish::Logs(docs) => {
                        logs = docs;
                        urgent = true;
                        dirty = true;
                    }
                    Publish::Stop => stop = true,
                }
            }
            if dirty
                && let Some(msg @ Message::Presence { state, client, .. }) = &latest
                && *client == self.client
            {
                let mut next = state
                    .as_ref()
                    .and_then(|s| serde_json::from_slice::<crate::PresenceState>(s).ok());
                if let Some(p) = next.as_mut() {
                    p.pointer = None;
                    p.playhead = None;
                }
                urgent |= next.is_none() || next != previous;
                previous = next;
                if let Ok(mut bytes) = encode_record(&msg.encode(), self.limit) {
                    if state.is_some() && !logs.is_empty() {
                        let named = logs
                            .iter()
                            .cloned()
                            .map(|d| (d, VersionVector::new()))
                            .collect();
                        if let Ok(r) = encode_record(
                            &Message::hello(client.clone(), named).encode(),
                            self.limit,
                        ) {
                            bytes.extend(r);
                        }
                    }
                    order += 1;
                    if urgent {
                        self.write(order, bytes);
                    } else {
                        let _ = motion.send((order, bytes));
                    }
                }
            }
            if stop {
                return;
            }
        }
    }
    fn moves(self, rx: Receiver<(u64, Vec<u8>)>) {
        let mut due = Instant::now();
        while let Ok(mut item) = rx.recv() {
            while let Some(wait) = due.checked_duration_since(Instant::now())
                && let Ok(new) = rx.recv_timeout(wait)
            {
                item = new;
            }
            due = Instant::now() + Duration::from_millis(300);
            self.write(item.0, item.1);
        }
    }
    fn write(&self, order: u64, bytes: Vec<u8>) {
        let dir = self.root.join(PRESENCE);
        let path = dir.join(format!("{}.{PRESENCE_EXT}", self.client));
        let tmp = dir.join(format!("{}.tmp-{}", self.client, new_generation()));
        let write = || -> Result<(), SyncError> {
            require_dir(&self.root.join(UPDATES))?;
            fs::write(&tmp, bytes).map_err(SyncError::io(&path))?;
            let mut latest = self.published.lock().unwrap();
            if *latest >= order {
                let _ = fs::remove_file(&tmp);
                return Ok(());
            }
            fs::rename(&tmp, &path).map_err(SyncError::io(&path))?;
            *latest = order;
            Ok(())
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&tmp);
            self.sink.send(Err(e));
        }
    }
}

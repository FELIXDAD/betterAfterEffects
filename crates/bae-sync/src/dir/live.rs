//! The desktop's low-latency path. The regular scan still owns discovery,
//! repairs and the folder's version. Tail already validated handles between
//! scans. A compacted log is a new file; the next scan supplies its handle.
//! No tail ever acknowledges data, creates files or advances the scan cursor.
use super::*;
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

type Wake = Arc<dyn Fn() + Send + Sync>;
type Input = Result<Message, SyncError>;

pub(crate) struct Front {
    incoming: Receiver<Input>,
    publishers: Vec<Mailbox>,
}

/// Each writer can be behind by at most one replaceable sample. A sharing
/// violation on the heartbeat must never tie up the motion writer.
#[derive(Clone)]
struct Mailbox {
    tx: Sender<Publish>,
    latest: Pending,
}

impl Mailbox {
    fn new() -> (Self, Receiver<Publish>) {
        let (tx, rx) = mpsc::channel();
        (
            Self {
                tx,
                latest: Arc::default(),
            },
            rx,
        )
    }
}

impl Front {
    pub(crate) fn send(&self, msg: Message) -> Result<(), SyncError> {
        let msg = Arc::new(msg);
        for writer in &self.publishers {
            if writer.latest.lock().unwrap().replace(msg.clone()).is_none() {
                writer
                    .tx
                    .send(Publish::State)
                    .map_err(|_| SyncError::Closed)?;
            }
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
        if self
            .0
            .send(msg.map(|m| m.in_small_blocks(|_| None)))
            .is_ok()
        {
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
    Presence(PathBuf, ClientId, u64),
    Stop,
}

enum Publish {
    State,
    Logs(Vec<DocKey>),
    Slots(bool),
    /// An update we appended to a log, as its record is there.
    Wrote(Vec<u8>),
    Stop,
}

/// Dropped before the client's lock. A previous link must never publish
/// over the next one's heartbeat, even on a reconnect during a stalled write.
pub(super) struct Live {
    log: Sender<Watch>,
    peers: Sender<Watch>,
    publish: Option<Sender<Publish>>,
    motion: Option<Sender<Publish>>,
    workers: Vec<JoinHandle<()>>,
    pub(super) wrote: Option<Instant>,
    active: Arc<Mutex<Option<Instant>>>,
    /// Who began to drag since the transport last looked.
    dragging: Arc<Mutex<Vec<ClientId>>>,
    /// When a sample of our own drag was last written.
    own_drag: Arc<Mutex<Option<Instant>>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.log.send(Watch::Stop);
        let _ = self.peers.send(Watch::Stop);
        for tx in self.publish.iter().chain(&self.motion) {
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
            motion: None,
            workers: Vec::new(),
            wrote: None,
            active,
            dragging: Arc::default(),
            own_drag: Arc::default(),
        };
        let follow = sink.clone();
        live.workers
            .push(spawn("bae-log-tail", move || tails(logs, follow))?);
        let receive = sink.clone();
        let scan = self.wake.clone();
        let dragging = Arc::clone(&live.dragging);
        live.workers.push(spawn("bae-peer-read", move || {
            peers_read(subscriptions, receive, scan, dragging)
        })?);
        let mut publishers = Vec::new();
        if !self.is_read_only() {
            let writer = Writer {
                root: self.root.clone(),
                client: self.client.clone(),
                limit: self.record_limit(),
                sink,
            };
            // The connector runs off the UI thread. Create the file before
            // publishing even the first heartbeat, including on reconnect:
            // macOS SMB caches an early negative lookup for many seconds.
            let slots = writer.create_slots(&writer.path()).ok();
            let ready = slots.is_some();
            let (status, rx) = Mailbox::new();
            let announce = status.tx.clone();
            let (motion, move_rx) = Mailbox::new();
            let pending = Arc::clone(&motion.latest);
            let pointer = writer.clone();
            let own_drag = Arc::clone(&live.own_drag);
            live.workers.push(spawn("bae-pointer", move || {
                pointer.moves(move_rx, pending, slots, announce, own_drag)
            })?);
            live.motion = Some(motion.tx.clone());
            publishers.push(motion);

            let pending = Arc::clone(&status.latest);
            live.workers.push(spawn("bae-presence", move || {
                writer.run(rx, pending, ready)
            })?);
            live.publish = Some(status.tx.clone());
            publishers.push(status);
        }
        self.live = Some(live);
        Ok(Front {
            incoming,
            publishers,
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
    /// We are dragging something: where we let go of it is to be written at
    /// once.
    pub(super) fn drags(&self, now: Instant) -> bool {
        self.own_drag
            .lock()
            .unwrap()
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(500))
    }
    /// `record`, an update, is in our log: tell the others.
    pub(super) fn wrote(&mut self, record: Vec<u8>) {
        self.wrote = Some(Instant::now());
        if let Some(tx) = &self.motion {
            let _ = tx.send(Publish::Wrote(record));
        }
    }
    pub(super) fn dragging(&self) -> Vec<ClientId> {
        std::mem::take(&mut *self.dragging.lock().unwrap())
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
    pub(super) fn peer(&self, path: &Path, client: ClientId, seq: u64) {
        let _ = self
            .peers
            .send(Watch::Presence(path.with_extension(LIVE_EXT), client, seq));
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
            // A drag writes to the log only when it ends.
            let moved = sink.2.lock().unwrap().map_or(idle, |t| t.elapsed());
            idle.min(moved) < Duration::from_secs(5)
        });
    }
}

// The ordinary heartbeat discovers live peers. A single bounded read of
// two slots keeps either version usable during a short or torn write.
pub(super) const LIVE_EXT: &str = "live";
// Optional trailing heartbeat record. Legacy readers use only the presence
// and log announcements. Never probe for motion until its file is ready.
pub(super) const READY: &[u8] = b"bae.live.1";
const SLOT: usize = 32 * 1024;
const MAX_SLOT: usize = 1024 * 1024;
// A zero-filled new file uses the initial stride. On growth write the
// complete second slot beyond the old pair before switching the stride.
// Slot zero stays at byte four across every transition.
const PREFIX: usize = 4;

struct Slots {
    file: File,
    stride: usize,
    second: bool,
}

impl Slots {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let size = (bytes.len() + PREFIX).next_power_of_two();
        if size > self.stride {
            self.file.set_len((size * 2) as u64)?;
            self.file.seek(SeekFrom::Start((size + PREFIX) as u64))?;
            self.file.write_all(bytes)?;
            self.file.rewind()?;
            self.file.write_all(&(size as u32).to_le_bytes())?;
            self.stride = size;
            self.second = false;
        } else {
            let offset = PREFIX + if self.second { self.stride } else { 0 };
            self.file.seek(SeekFrom::Start(offset as u64))?;
            self.file.write_all(bytes)?;
            self.second = !self.second;
        }
        Ok(())
    }
}

fn read_slots(file: &mut File, buf: &mut Vec<u8>, stride: &mut usize) -> io::Result<()> {
    file.rewind()?;
    buf.resize(*stride * 2, 0);
    file.read_exact(buf)?;
    let size = u32::from_le_bytes(buf[..PREFIX].try_into().unwrap()) as usize;
    if size != 0 && (!(SLOT..=MAX_SLOT).contains(&size) || !size.is_power_of_two()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let old = buf.len();
    *stride = size.max(SLOT);
    buf.resize(*stride * 2, 0);
    if old < buf.len() {
        file.read_exact(&mut buf[old..])?;
    }
    Ok(())
}

// Very large selections travel intact on the normal heartbeat. Bound
// motion memory even for pathological input, preserving cursor and time.
fn motion_record(msg: &Message, limit: usize) -> Option<Vec<u8>> {
    let cap = limit.min(MAX_SLOT - RECORD_HEADER - PREFIX - SAID_ROOM);
    if msg.encoded_len() <= cap {
        return encode_record(&msg.encode(), cap).ok();
    }
    let Message::Presence {
        client,
        seq,
        ttl_ms,
        state: Some(bytes),
    } = msg
    else {
        return None;
    };
    let p = serde_json::from_slice::<crate::PresenceState>(bytes).ok()?;
    let small = crate::PresenceState {
        user: p.user,
        name: p.name,
        color: p.color,
        line: p.line,
        pointer: p.pointer,
        playhead: p.playhead,
        ..Default::default()
    };
    let msg = Message::Presence {
        client: client.clone(),
        seq: *seq,
        ttl_ms: *ttl_ms,
        state: Some(serde_json::to_vec(&small).ok()?),
    };
    encode_record(&msg.encode(), cap).ok()
}

/// Whether a presence shows values that are being dragged.
fn previews(msg: &Message) -> bool {
    let Message::Presence {
        state: Some(state), ..
    } = msg
    else {
        return false;
    };
    serde_json::from_slice::<crate::PresenceState>(state)
        .is_ok_and(|s| s.extra.contains_key("preview"))
}

/// Our last updates go along with our presence, once they are in our logs:
/// those who follow us have them without opening a log, or finding a new one
/// first. They are numbered, so that a reader knows whether it saw them all;
/// what it missed, or is too large, the next scan reads from the log.
struct Said {
    last: u64,
    recent: VecDeque<(Instant, Vec<u8>)>,
}

/// Starts the updates in a slot: the number of the last one, how many.
const SAID: &[u8] = b"bae.said.1";
/// Bytes of updates in a slot at most, and how long each stays there.
const SAID_BYTES: usize = 16 * 1024;
const SAID_FOR: Duration = Duration::from_secs(3);
const SAID_ROOM: usize = SAID_BYTES + 2 * RECORD_HEADER + SAID.len() + 12;

impl Said {
    fn new() -> Self {
        // A later link of ours counts on from more than this one can reach.
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        Self {
            last: now.map_or(0, |t| t.as_micros() as u64),
            recent: VecDeque::new(),
        }
    }

    fn add(&mut self, record: Vec<u8>) {
        self.last += 1;
        if record.len() > SAID_BYTES {
            self.recent.clear();
            return;
        }
        self.recent.push_back((Instant::now(), record));
        let mut bytes: usize = self.recent.iter().map(|(_, r)| r.len()).sum();
        while bytes > SAID_BYTES {
            bytes -= self.recent.pop_front().map_or(0, |(_, r)| r.len());
        }
    }

    fn append_to(&mut self, slot: &mut Vec<u8>) {
        while self
            .recent
            .front()
            .is_some_and(|(at, _)| at.elapsed() > SAID_FOR)
        {
            self.recent.pop_front();
        }
        let mut head = SAID.to_vec();
        head.extend(self.last.to_le_bytes());
        head.extend((self.recent.len() as u32).to_le_bytes());
        slot.extend(encode_record(&head, MAX_RECORD).expect("a short record"));
        self.recent.iter().for_each(|(_, r)| slot.extend(r));
    }
}

/// What a slot says.
struct Heard<'a> {
    seq: u64,
    presence: Message,
    /// The number of the last of `updates`.
    last: u64,
    updates: Vec<&'a [u8]>,
}

fn hear<'a>(slot: &'a [u8], client: &ClientId) -> Option<Heard<'a>> {
    let (payload, used) = next_record(slot)?;
    let presence = Message::decode(payload).ok()?;
    let seq = match &presence {
        Message::Presence {
            client: owner, seq, ..
        } if owner == client => *seq,
        _ => return None,
    };
    // Half written: the presence alone.
    let (last, updates) = hear_updates(&slot[used..]).unwrap_or_default();
    Some(Heard {
        seq,
        presence,
        last,
        updates,
    })
}

fn hear_updates(said: &[u8]) -> Option<(u64, Vec<&[u8]>)> {
    let (head, mut at) = next_record(said)?;
    let (last, count) = head.strip_prefix(SAID)?.split_at_checked(8)?;
    let count = u32::from_le_bytes(count.try_into().ok()?);
    let mut updates = Vec::new();
    for _ in 0..count {
        let (update, used) = next_record(&said[at..])?;
        updates.push(update);
        at += used;
    }
    Some((u64::from_le_bytes(last.try_into().ok()?), updates))
}

/// What `client` said last, of the two slots.
fn heard<'a>(bytes: &'a [u8], client: &ClientId) -> Option<Heard<'a>> {
    let stride = bytes.len() / 2;
    bytes
        .get(PREFIX..)?
        .chunks(stride)
        .take(2)
        .filter_map(|slot| hear(slot, client))
        .max_by_key(|h| (h.seq, h.last))
}

struct Peer {
    client: ClientId,
    file: Option<File>,
    stride: usize,
    seq: u64,
    /// The number of their last update we have ([`Said`]).
    said: u64,
    due: Instant,
    /// When we last heard of them: a heartbeat too.
    last: Instant,
    /// When they last did something, and what their presence said then.
    active: Instant,
    state: Option<Vec<u8>>,
    moving: bool,
}

/// How long until a peer's file is read again, `idle` after they last did
/// something: an edit waits for the next read. Of all `peers` together about
/// fifty times a second at most (a slot pair each, 3 MB/s), so that many of
/// us leave the share's bandwidth to the footage.
fn pace(moving: bool, idle: Duration, peers: usize) -> Duration {
    let ms = if moving && idle < Duration::from_millis(500) {
        40
    } else if idle < Duration::from_secs(5) {
        60
    } else if idle < Duration::from_secs(60) {
        100
    } else {
        240
    };
    Duration::from_millis(ms.max(20 * peers as u64))
}

#[cfg(test)]
fn newest(bytes: &[u8], client: &ClientId, after: u64) -> Option<Message> {
    heard(bytes, client)
        .filter(|h| h.seq > after)
        .map(|h| h.presence)
}

impl Peer {
    fn poll(
        &mut self,
        path: &Path,
        buf: &mut Vec<u8>,
        sink: &Sink,
        scan: &AtomicBool,
        dragging: &Mutex<Vec<ClientId>>,
        peers: usize,
    ) {
        let now = Instant::now();
        if self.due > now {
            return;
        }
        let mut read = || -> io::Result<()> {
            if self.file.is_none() {
                // File::open allows shared reads, writes and deletes on
                // Windows. Use the log reader's uncached mode on macOS.
                self.file = Some(open_log_to_read(path)?);
                self.stride = SLOT;
            }
            read_slots(self.file.as_mut().unwrap(), buf, &mut self.stride)
        };
        if read().is_err() {
            self.file = None;
        } else if let Some(heard) = heard(buf, &self.client) {
            if heard.last > self.said {
                // Their edits first: a drag's preview ends with its value.
                let first = heard.last + 1 - heard.updates.len() as u64;
                for (n, update) in (first..).zip(&heard.updates) {
                    if n > self.said
                        && let Ok(msg @ Message::Updates { .. }) = Message::decode(update)
                    {
                        sink.send(Ok(msg));
                    }
                }
                if first > self.said + 1 {
                    // Missed some, or too large: in their log.
                    scan.store(true, Ordering::Relaxed);
                }
                self.said = heard.last;
                self.last = now;
                self.active = now;
            }
            if heard.seq > self.seq {
                self.seq = heard.seq;
                self.last = now;
                if let Message::Presence { state, .. } = &heard.presence
                    && *state != self.state
                {
                    self.state.clone_from(state);
                    self.active = now;
                }
                let was_moving = self.moving;
                self.moving = previews(&heard.presence);
                if self.moving {
                    *sink.2.lock().unwrap() = Some(now);
                    if !was_moving {
                        dragging.lock().unwrap().push(self.client.clone());
                    }
                }
                sink.send(Ok(heard.presence));
            }
        }
        // On a slow link no more than a quarter of the time goes into reading.
        let took = now.elapsed();
        self.due = now + pace(self.moving, self.active.elapsed(), peers).max(took * 4);
    }
}

fn peers_read(
    rx: Receiver<Watch>,
    sink: Sink,
    scan: Arc<AtomicBool>,
    dragging: Arc<Mutex<Vec<ClientId>>>,
) {
    let mut peers = BTreeMap::<PathBuf, Peer>::new();
    let mut buf = vec![0; 2 * SLOT];
    loop {
        let next = peers
            .values()
            .map(|p| p.due)
            .min()
            .map_or(Duration::from_secs(60), |due| {
                due.saturating_duration_since(Instant::now())
            });
        match rx.recv_timeout(next) {
            Ok(Watch::Presence(path, client, seq)) => {
                let now = Instant::now();
                let peer = peers.entry(path).or_insert(Peer {
                    client,
                    file: None,
                    stride: SLOT,
                    seq,
                    said: 0,
                    due: now,
                    last: now,
                    active: now,
                    state: None,
                    moving: false,
                });
                // A reconnect may have replaced the file under our handle.
                if seq > peer.seq {
                    peer.file = None;
                    peer.last = now;
                    peer.due = now;
                    peer.seq = seq;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        let count = peers.len();
        peers.retain(|path, peer| {
            peer.poll(path, &mut buf, &sink, &scan, &dragging, count);
            peer.last.elapsed() < Duration::from_secs(12)
        });
    }
}

type Pending = Arc<Mutex<Option<Arc<Message>>>>;

#[derive(Clone)]
struct Writer {
    root: PathBuf,
    client: ClientId,
    limit: usize,
    sink: Sink,
}

fn sharing_violation(e: &io::Error) -> bool {
    // (Busy: a Mac, of a file that a Windows computer has open.)
    matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy
    ) || cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

impl Writer {
    fn path(&self) -> PathBuf {
        self.root
            .join(PRESENCE)
            .join(format!("{}.{LIVE_EXT}", self.client))
    }

    // The client lock gives us exclusive write access. Keep existing
    // readers on the same file across reconnects: unlinking an open file
    // can leave its name delete-pending on Windows.
    fn create_slots(&self, path: &Path) -> io::Result<Slots> {
        let mut stride = SLOT;
        let f = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => {
                let size = (meta.len() / 2) as usize;
                if (SLOT..=MAX_SLOT).contains(&size) && size.is_power_of_two() {
                    stride = size;
                }
                let mut file = OpenOptions::new().write(true).open(path)?;
                // Clear both record headers before resetting the stride.
                file.seek(SeekFrom::Start((stride + PREFIX) as u64))?;
                file.write_all(&[0; RECORD_HEADER])?;
                file.rewind()?;
                let mut first = [0; PREFIX + RECORD_HEADER];
                first[..PREFIX].copy_from_slice(&(stride as u32).to_le_bytes());
                file.write_all(&first)?;
                file
            }
            Ok(_) => return Err(io::ErrorKind::InvalidInput.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                OpenOptions::new().write(true).create_new(true).open(path)?
            }
            Err(e) => return Err(e),
        };
        f.set_len((2 * stride) as u64)?;
        Ok(Slots {
            file: f,
            stride,
            second: false,
        })
    }

    fn moves(
        self,
        rx: Receiver<Publish>,
        pending: Pending,
        mut file: Option<Slots>,
        announce: Sender<Publish>,
        own_drag: Arc<Mutex<Option<Instant>>>,
    ) {
        let path = self.path();
        let mut presence = None;
        let mut said = Said::new();
        while let Ok(first) = rx.recv() {
            let (mut stop, mut changed) = (false, false);
            for item in std::iter::once(first).chain(rx.try_iter()) {
                match item {
                    Publish::State => {
                        let Some(msg) = pending.lock().unwrap().take() else {
                            continue;
                        };
                        if !matches!(&*msg, Message::Presence {client, ..} if *client == self.client)
                        {
                            continue;
                        }
                        if previews(&msg) {
                            *own_drag.lock().unwrap() = Some(Instant::now());
                        }
                        if let Some(record) = motion_record(&msg, self.limit) {
                            presence = Some(record);
                            changed = true;
                        }
                    }
                    Publish::Wrote(record) => {
                        said.add(record);
                        changed = true;
                    }
                    Publish::Stop => stop = true,
                    Publish::Logs(_) | Publish::Slots(_) => {}
                }
            }
            // Nobody listens before our first presence; the logs have it all.
            if let (true, Some(presence)) = (changed, &presence) {
                let ready = file.is_some();
                if !ready {
                    file = self.create_slots(&path).ok();
                }
                let mut bytes = presence.clone();
                said.append_to(&mut bytes);
                if let Some(f) = &mut file
                    && f.write(&bytes).is_err()
                {
                    file = None;
                }
                if ready != file.is_some() {
                    let _ = announce.send(Publish::Slots(file.is_some()));
                }
            }
            if stop {
                break;
            }
        }
        // The file stays, for the day after which the presence scan clears it.
        // While a peer has it open, a server keeps a deleted file's name taken
        // (SMB's "delete pending"), so a link made again within seconds could
        // neither open nor create it, and that peer would see no motion.
    }

    // Keep the legacy heartbeat, selection, leave and log announcements.
    // Motion samples never require an atomic rename, even during a drag that
    // lasts longer than the heartbeat interval.
    fn run(self, rx: Receiver<Publish>, pending: Pending, mut ready: bool) {
        let mut latest = None;
        let mut previous = None;
        let mut logs = Vec::new();
        let mut due = Instant::now();
        while let Ok(first) = rx.recv() {
            let mut stop = false;
            let mut announce = false;
            let mut dirty = false;
            for item in std::iter::once(first).chain(rx.try_iter()) {
                match item {
                    Publish::State => {
                        latest = pending.lock().unwrap().take();
                        dirty = true;
                    }
                    Publish::Slots(available) => {
                        ready = available;
                        announce = true;
                    }
                    Publish::Logs(docs) => {
                        logs = docs;
                        announce = true;
                    }
                    Publish::Wrote(_) => {}
                    Publish::Stop => stop = true,
                }
            }
            if (dirty || announce)
                && let Some(Message::Presence {
                    state,
                    client,
                    seq,
                    ttl_ms,
                }) = latest.as_deref()
                && *client == self.client
            {
                let mut next = state
                    .as_ref()
                    .and_then(|s| serde_json::from_slice::<crate::PresenceState>(s).ok());
                let playhead = next.as_mut().and_then(|p| {
                    p.extra.remove("preview");
                    p.pointer = None;
                    p.playhead.take()
                });
                if announce || next.is_none() || next != previous || Instant::now() >= due {
                    let mut snapshot = next.clone();
                    if let Some(p) = &mut snapshot {
                        p.playhead = playhead;
                    }
                    let msg = Message::Presence {
                        client: client.clone(),
                        seq: seq.saturating_sub(u64::from(state.is_some())),
                        ttl_ms: *ttl_ms,
                        state: snapshot.as_ref().and_then(|p| serde_json::to_vec(p).ok()),
                    };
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
                        if state.is_some()
                            && ready
                            && let Ok(marker) = encode_record(READY, self.limit)
                        {
                            bytes.extend(marker);
                        }
                        match self.write(bytes) {
                            Err(e) => self.sink.send(Err(e)),
                            Ok(false) => {}
                            Ok(true) => {
                                previous = next;
                                due = Instant::now()
                                    + Duration::from_millis(u64::from(*ttl_ms / 3).min(4000));
                            }
                        }
                    }
                }
            }
            if stop {
                return;
            }
        }
    }

    fn write(&self, bytes: Vec<u8>) -> Result<bool, SyncError> {
        let dir = self.root.join(PRESENCE);
        let path = dir.join(format!("{}.{PRESENCE_EXT}", self.client));
        let tmp = dir.join(format!("{}.tmp-{}", self.client, new_generation()));
        require_dir(&self.root.join(UPDATES))?;
        if let Err(e) = fs::write(&tmp, bytes) {
            let _ = fs::remove_file(&tmp);
            return Err(SyncError::io(&path)(e));
        }
        let rename = || {
            for ms in [10, 35, 100] {
                match fs::rename(&tmp, &path) {
                    Err(e) if sharing_violation(&e) => {
                        std::thread::sleep(Duration::from_millis(ms))
                    }
                    result => return result,
                }
            }
            fs::rename(&tmp, &path)
        };
        if let Err(e) = rename() {
            let _ = fs::remove_file(&tmp);
            // A locked heartbeat can wait for the next sample. Never
            // disconnect a healthy document over a sharing violation.
            if sharing_violation(&e) {
                return Ok(false);
            }
            return Err(SyncError::io(&path)(e));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PointerPos, PresenceState};

    fn sample(seq: u64, name: &str) -> Message {
        let mut p = PresenceState {
            name: name.into(),
            pointer: Some(PointerPos {
                at: Some([seq as f64, 0.]),
                ..Default::default()
            }),
            ..Default::default()
        };
        p.extra.insert("preview".into(), seq.into());
        Message::Presence {
            client: ClientId::new("writer").unwrap(),
            seq,
            ttl_ms: 15_000,
            state: Some(serde_json::to_vec(&p).unwrap()),
        }
    }

    #[test]
    fn torn_or_stale_slots_cannot_rewind_a_peer_or_impersonate_another() {
        let writer = ClientId::new("writer").unwrap();
        let mut buf = vec![0; SLOT * 2];
        let record = |n| encode_record(&sample(n, "test").encode(), SLOT - RECORD_HEADER).unwrap();
        let old = record(20);
        let new = record(28);
        buf[SLOT + PREFIX..SLOT + PREFIX + old.len()].copy_from_slice(&old);
        buf[PREFIX..PREFIX + new.len()].copy_from_slice(&new);
        assert!(matches!(
            newest(&buf, &writer, 19),
            Some(Message::Presence { seq: 28, .. })
        ));
        assert!(newest(&buf, &writer, 28).is_none());
        assert!(newest(&buf, &ClientId::new("other").unwrap(), 0).is_none());
        buf[PREFIX + new.len() - 1] ^= 1;
        assert!(matches!(
            newest(&buf, &writer, 19),
            Some(Message::Presence { seq: 20, .. })
        ));
        assert!(newest(&buf, &writer, 20).is_none());
        assert!(newest(&buf[..SLOT + old.len() - 1], &writer, 0).is_none());
    }

    /// Heartbeats show that somebody is there, not that they do something:
    /// only that has their file read more often.
    #[test]
    fn heartbeats_do_not_count_as_doing_something() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("writer.live");
        let (tx, _rx) = mpsc::channel();
        let sink = Sink(tx, Arc::new(|| {}), Arc::default());
        let (scan, dragging) = (AtomicBool::new(false), Mutex::default());
        let before = Instant::now() - Duration::from_secs(8);
        let mut peer = Peer {
            client: ClientId::new("writer").unwrap(),
            file: None,
            stride: SLOT,
            seq: 0,
            said: 0,
            due: before,
            last: before,
            active: before,
            state: None,
            moving: false,
        };
        let mut hear = |seq: u64, name: &str| {
            let state = PresenceState {
                name: name.into(),
                ..Default::default()
            };
            let msg = Message::Presence {
                client: ClientId::new("writer").unwrap(),
                seq,
                ttl_ms: 15_000,
                state: serde_json::to_vec(&state).ok(),
            };
            let record = encode_record(&msg.encode(), MAX_RECORD).unwrap();
            let mut bytes = vec![0; PREFIX + 2 * SLOT];
            bytes[PREFIX..PREFIX + record.len()].copy_from_slice(&record);
            fs::write(&path, bytes).unwrap();
            peer.file = None;
            (peer.due, peer.last, peer.active) = (before, before, before);
            let mut buf = vec![0; 2 * SLOT];
            peer.poll(&path, &mut buf, &sink, &scan, &dragging, 1);
            (peer.last > before, peer.active > before)
        };
        assert_eq!(hear(1, "here"), (true, true));
        assert_eq!(hear(2, "here"), (true, false));
        assert_eq!(hear(3, "elsewhere"), (true, true));

        let secs = Duration::from_secs;
        let ms = |moving, idle, peers| pace(moving, idle, peers).as_millis();
        assert_eq!([ms(true, secs(0), 1), ms(false, secs(0), 1)], [40, 60]);
        assert_eq!([ms(false, secs(9), 1), ms(false, secs(90), 1)], [100, 240]);
        // Ten of us: each reads nine files, five times a second.
        assert_eq!(ms(true, secs(0), 9), 180);
    }

    #[test]
    fn updates_go_along_numbered_and_large_ones_leave_a_gap() {
        let writer = ClientId::new("writer").unwrap();
        let presence = encode_record(&sample(4, "editor").encode(), MAX_RECORD).unwrap();
        let record = |bytes: &[u8]| encode_record(bytes, MAX_RECORD).unwrap();
        let mut said = Said::new();
        let start = said.last;
        said.add(record(b"one"));
        said.add(record(b"two"));
        let slot = |said: &mut Said| {
            let mut slot = presence.clone();
            said.append_to(&mut slot);
            slot
        };
        let both = slot(&mut said);
        let got = hear(&both, &writer).unwrap();
        assert_eq!((got.seq, got.last - start), (4, 2));
        assert_eq!(got.updates, [b"one", b"two"]);
        // Torn inside the last update: the presence still counts.
        let got = hear(&both[..both.len() - 1], &writer).unwrap();
        assert_eq!((got.seq, got.last, got.updates.len()), (4, 0, 0));
        // Too large to go along: a reader misses number three.
        said.add(record(&vec![0; SAID_BYTES + 1]));
        said.add(record(b"four"));
        let after = slot(&mut said);
        let got = hear(&after, &writer).unwrap();
        assert_eq!((got.last - start, got.updates.len()), (4, 1));
        // No more of them than fit.
        for _ in 0..40 {
            said.add(record(&[7; 1000]));
        }
        assert!(slot(&mut said).len() <= presence.len() + SAID_ROOM);
    }

    #[test]
    fn slots_precede_publication_even_on_reconnect_and_grow_for_a_thousand_layers() {
        use bae_model::{PrimPath, Time};
        let tmp = tempfile::tempdir().unwrap();
        let client = ClientId::new("writer").unwrap();
        let path = tmp.path().join(PRESENCE).join("writer.live");
        for seq in [2, 4] {
            let mut link =
                DirTransport::open(tmp.path(), client.clone(), DirConfig::default()).unwrap();
            let front = link.start_live(Arc::new(|| {})).unwrap();
            // We haven't even sent the first heartbeat yet.
            let mut reader = open_log_to_read(&path).unwrap();
            let mut stride = SLOT;
            let mut buf = Vec::new();
            read_slots(&mut reader, &mut buf, &mut stride).unwrap();
            // The second link goes on with the file the first one grew.
            assert_eq!(stride > SLOT, seq == 4);
            assert!(newest(&buf, &client, 0).is_none());
            let mut msg = sample(seq, "editor");
            let Message::Presence {
                state: Some(bytes), ..
            } = &mut msg
            else {
                unreachable!()
            };
            let mut p: PresenceState = serde_json::from_slice(bytes).unwrap();
            p.selection = (0..1000)
                .map(|i| PrimPath::new(&format!("/comps/main/layers/selected_layer_{i}")).unwrap())
                .collect();
            p.playhead = Some(crate::Playhead {
                comp: PrimPath::new("/comps/main").unwrap(),
                time: Time::ZERO,
            });
            *bytes = serde_json::to_vec(&p).unwrap();
            assert!(msg.encoded_len() > SLOT);
            front.send(msg.clone()).unwrap();
            let start = Instant::now();
            loop {
                read_slots(&mut reader, &mut buf, &mut stride).unwrap();
                if let Some(got) = newest(&buf, &client, 0) {
                    assert_eq!(got.encode(), msg.encode());
                    assert!(stride > SLOT);
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
            // Even over the hard cap, keep the pointer and playhead.
            let small = motion_record(&msg, SLOT).unwrap();
            let Message::Presence {
                state: Some(bytes), ..
            } = Message::decode(next_record(&small).unwrap().0).unwrap()
            else {
                panic!()
            };
            let reduced: PresenceState = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(reduced.pointer, p.pointer);
            assert_eq!(reduced.playhead, p.playhead);
        }
    }

    #[cfg(feature = "test-nas")]
    fn wait(mut ready: impl FnMut() -> bool) {
        let limit = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(feature = "test-nas")]
    #[test]
    fn reconnect_reuses_a_held_file_and_a_missing_file_never_blocks_the_link() {
        let tmp = tempfile::tempdir().unwrap();
        let client = ClientId::new("writer").unwrap();
        let open = || {
            let mut link =
                DirTransport::open(tmp.path(), client.clone(), DirConfig::default()).unwrap();
            let front = link.start_live(Arc::new(|| {})).unwrap();
            (link, front)
        };
        let path = tmp.path().join(PRESENCE).join("writer.live");
        let heartbeat = path.with_extension(PRESENCE_EXT);
        let (link, front) = open();
        let hold = test_fs::Reader::hold(&path);
        let mut reader = open_log_to_read(&path).unwrap();
        let mut buf = vec![0; SLOT * 2];
        let mut read = || {
            reader.rewind().unwrap();
            reader.read_exact(&mut buf).unwrap();
            newest(&buf, &client, 0)
        };
        for seq in [2, 4] {
            front.send(sample(seq, "first")).unwrap();
            wait(|| matches!(read(), Some(Message::Presence { seq: n, .. }) if n == seq));
        }
        drop(front);
        drop(link);
        assert!(path.exists());
        let (link, front) = open();
        assert!(read().is_none());
        front.send(sample(6, "second")).unwrap();
        wait(|| matches!(read(), Some(Message::Presence { seq: 6, .. })));
        drop(reader);
        drop(hold);
        drop(front);
        drop(link);
        // Kept for whoever still has it open; see `moves`.
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();

        // A name that is still delete-pending. Heartbeats and the
        // connection remain usable. A later sample reenables preview.
        let denied = test_fs::Reader::hold(&path);
        let (_link, front) = open();
        front.send(sample(8, "fallback")).unwrap();
        let announced = |seq, ready| {
            fs::read(&heartbeat).is_ok_and(|bytes| {
            let (records, _) = parse_records(&bytes);
            matches!(records.first().and_then(|p| Message::decode(p).ok()), Some(Message::Presence {seq:n, ..}) if n==seq)
                && (records.last() == Some(&READY)) == ready
        })
        };
        wait(|| announced(7, false));
        assert!(!path.exists());
        assert!(front.recv().is_none());
        drop(denied);
        front.send(sample(10, "fallback")).unwrap();
        wait(|| announced(9, true));
        assert!(matches!(
            newest(&fs::read(path).unwrap(), &client, 0),
            Some(Message::Presence { seq: 10, .. })
        ));
    }

    #[cfg(feature = "test-nas")]
    #[test]
    fn sharing_conflict_on_heartbeat_does_not_block_motion_or_break_legacy_readers() {
        let tmp = tempfile::tempdir().unwrap();
        let writer = ClientId::new("writer").unwrap();
        let mut t = DirTransport::open(tmp.path(), writer.clone(), DirConfig::default()).unwrap();
        let front = t.start_live(Arc::new(|| {})).unwrap();
        let dir = tmp.path().join(PRESENCE);
        let heartbeat = dir.join("writer.presence");
        let live = dir.join("writer.live");
        front.send(sample(2, "initial")).unwrap();
        wait(|| heartbeat.exists() && live.exists());
        let first = fs::read(&heartbeat).unwrap();
        let hold = test_fs::Reader::hold(&heartbeat);
        let _open = test_fs::Reader::hold(&live);
        let mut reader = open_log_to_read(&live).unwrap();
        let mut buf = vec![0; 2 * SLOT];
        let mut follow = |seq| {
            wait(|| {
                reader.rewind().unwrap();
                reader.read_exact(&mut buf).unwrap();
                matches!(newest(&buf, &writer, 0), Some(Message::Presence { seq: n, .. }) if n == seq)
            });
        };
        follow(2);
        for seq in [4, 8, 10, 16] {
            front.send(sample(seq, "changed")).unwrap();
            follow(seq);
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(fs::read(&heartbeat).unwrap(), first);
        assert!(front.recv().is_none());
        drop(hold);
        front.send(sample(18, "available")).unwrap();
        follow(18);
        // Not the one before, which waited for its reader to let go.
        wait(|| {
            fs::read(&heartbeat).is_ok_and(|bytes| {
                let (records, _) = parse_records(&bytes);
                let first = records.first().and_then(|p| Message::decode(p).ok());
                matches!(first, Some(Message::Presence { seq: 17, .. }))
            })
        });
        let mut legacy = DirTransport::open_read_only(
            tmp.path(),
            ClientId::new("legacy").unwrap(),
            DirConfig::default(),
        )
        .unwrap();
        legacy.poll_presence();
        let Message::Presence {
            seq: 17,
            state: Some(bytes),
            ..
        } = legacy.inbox.pop_front().unwrap()
        else {
            panic!("missing heartbeat")
        };
        let state: PresenceState = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state.name, "available");
        assert!(state.pointer.is_none() && !state.extra.contains_key("preview"));
        assert!(legacy.inbox.is_empty());
        assert_eq!(reader.metadata().unwrap().len(), (2 * SLOT) as u64);
    }
}

//! [`ThreadedTransport`]: runs a blocking transport on its own thread.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bae_model::loro::{LoroDoc, VersionVector};

use crate::error::SyncError;
use crate::protocol::{DocKey, Message};
use crate::transport::{LinkNotes, Transport, check_size};

type Notify = Box<dyn Fn() + Send>;

/// How far the worker got with what `send` queued, in messages, for
/// [`ThreadedTransport::stalled`].
#[derive(Debug, Default)]
struct Stall {
    /// Messages `send` queued.
    queued: u64,
    /// Messages the worker handed to the inner transport.
    handed: u64,
    /// Since when messages wait without the worker handing any of them over
    /// (`None`: nothing waits).
    since: Option<Instant>,
    /// [`ThreadedTransport::stuck`] reported this stall: the worker wakes the
    /// stage thread once it ended (it handed a message over).
    watched: bool,
}

/// What the stage thread hands the worker.
enum Out {
    /// A message and its size as counted in [`Backlog::queued`].
    Msg(Message, usize),
    /// [`Transport::send_snapshot_of`]: a message the worker makes. Counted as
    /// one of a byte.
    Snapshot(DocKey, LoroDoc),
    /// [`Transport::set_held_docs`] for the inner transport, after what was
    /// sent before it and before what comes after (a [`Out::Close`] too).
    /// No message: not counted in [`Backlog::queued`] nor in a [`Stall`].
    HeldDocs(BTreeSet<DocKey>),
    /// [`Transport::forget`] for the inner transport, in order with the
    /// messages like [`Out::HeldDocs`].
    Forget(DocKey),
    /// [`Transport::close`] the inner transport once everything before this
    /// was sent.
    Close,
}

/// What waits, for [`Transport::backlog`]: shared by the stage thread and the
/// worker.
#[derive(Debug, Default)]
struct Backlog {
    /// About how many bytes `send` queued that the worker has not handed to
    /// the inner transport yet.
    queued: AtomicUsize,
    /// The inner transport's own backlog, as the worker last saw it.
    inner: AtomicUsize,
    /// [`Transport::backlog`] reported more than 0 since the worker last saw
    /// everything gone: a session may be holding back for it, so the worker
    /// wakes the stage thread once it all left.
    watched: AtomicBool,
    stall: Mutex<Stall>,
    /// The inner transport's [`Transport::notes`] as the worker last copied
    /// them, and how often they changed ([`Transport::notes_seq`]).
    notes: Mutex<LinkNotes>,
    notes_seq: AtomicU64,
}

impl Backlog {
    fn total(&self) -> usize {
        self.queued
            .load(Ordering::Acquire)
            .saturating_add(self.inner.load(Ordering::Acquire))
    }

    fn stall(&self) -> std::sync::MutexGuard<'_, Stall> {
        self.stall.lock().unwrap()
    }

    fn notes(&self) -> std::sync::MutexGuard<'_, LinkNotes> {
        self.notes.lock().unwrap()
    }
}

/// Copies the inner transport's notes when its [`Transport::notes_seq`]
/// moved: an integer comparison per call of the inner transport.
struct NotesCopier {
    seen: u64,
}

impl NotesCopier {
    /// Whether they changed. The inner `notes_seq` may move with notes that
    /// are the same (a shared folder sets the same `last_error` again on
    /// every poll while a log stays unreadable): then nothing is copied, and
    /// this transport's own `notes_seq` does not move, so the stage thread
    /// is not woken for it.
    fn sync<T: Transport>(&mut self, inner: &T, backlog: &Backlog) -> bool {
        let seq = inner.notes_seq();
        if seq == self.seen {
            return false;
        }
        self.seen = seq;
        let fresh = inner.notes();
        let mut kept = backlog.notes();
        if *kept == fresh {
            return false;
        }
        *kept = fresh;
        backlog.notes_seq.fetch_add(1, Ordering::AcqRel);
        true
    }
}

/// Moves a transport with slow I/O (the shared folder on a NAS, a socket) to a
/// background thread. `send` and `recv` only touch in-memory queues, so
/// [`crate::SyncSession::pump`] never waits for the disk or the network.
///
/// The worker polls the inner transport every `tick`, and calls `on_receive`
/// after queuing new messages: hook it to "request a repaint" or "pump soon" so the
/// stage thread picks them up. It also calls it once everything sent has left
/// (the queue and the inner transport's [`Transport::backlog`] are empty) if
/// `backlog` reported more than 0 since it last did: a session that held back
/// sends for it ([`crate::SessionConfig::max_backlog`]) goes on. That is at
/// the end of the worker's round that emptied it, or at most a `tick` later.
/// And when the inner transport's [`Transport::notes`] changed (not only its
/// `notes_seq`: notes that are the same as before wake nothing), so whoever
/// shows them (unsynced documents of [`crate::LinkNotes::not_written`]) sees
/// the change on that pump: once the round's sends were handed over, for a
/// change they made, before the worker reads again (the first read after a
/// long stall polls a shared folder at once, which may take a while again);
/// at the end of the round for one its reads made.
///
/// [`Transport::backlog`] is what `send` queued that the worker has not handed
/// over yet plus the inner transport's backlog as the worker last saw it.
///
/// A failed `send` of the inner transport surfaces through a later `recv`.
/// `send` itself fails only for a message over the inner transport's
/// [`Transport::max_message_size`] ([`SyncError::MessageTooLarge`]: not
/// queued, the link goes on), and with [`SyncError::Closed`] after `close`
/// or once the worker has ended: the inner `recv` reported `Closed` (e.g. the
/// peer closed the link, which `recv` reports too), or the inner transport
/// panicked (a bug; then `recv` reports only `Closed`, and the panic message
/// is in the log).
/// [`Transport::close`] waits until everything queued was handed to the inner
/// transport, then closes that (which may wait until the messages arrived, see
/// its `close`), and returns the first error that `recv` did not report yet, so
/// a last write that failed is not lost silently. Dropping also waits until
/// everything queued was handed over, but does not close the inner transport
/// (it is dropped) and reports nothing.
///
/// [`stalled`](Self::stalled) tells when the worker is stuck in one call of the
/// inner transport (a NAS that does not answer) while messages wait. Once
/// [`stuck`](Self::stuck) reported such a stall, the worker also calls
/// `on_receive` once it ended (it handed a message over, also when more was
/// queued meanwhile: what waits then has waited only since), after that
/// round's sends and before it reads again, so whoever shows the link as
/// stuck sees that end without pumping on a timer.
///
/// [`Transport::notes`] are the inner transport's as the worker last saw them:
/// it copies them whenever they changed, after every call of the inner
/// transport and before it hands on a message that call received (so notes
/// from the shared folder's first scan are here once its `Hello` is).
/// [`Transport::notes_seq`] moves only when the copy changed.
///
/// [`Transport::max_message_size`] is the inner transport's, read once by
/// [`spawn`](Self::spawn). `send` refuses a larger message itself, at once
/// ([`SyncError::MessageTooLarge`]; nothing is queued or counted in the
/// backlog), instead of queuing it for the worker, whose failed send would
/// come back through `recv` as if the link had failed.
pub struct ThreadedTransport {
    live: Option<crate::dir::live::Front>,
    tx: Option<Sender<Out>>,
    rx: Receiver<Result<Message, SyncError>>,
    worker: Option<JoinHandle<()>>,
    backlog: Arc<Backlog>,
    max_message: Option<usize>,
}

impl std::fmt::Debug for ThreadedTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThreadedTransport").finish_non_exhaustive()
    }
}

impl ThreadedTransport {
    pub(crate) fn folder(
        mut dir: crate::DirTransport,
        tick: Duration,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let live = dir.start_live(wake.clone())?;
        let mut transport = Self::try_spawn(dir, tick, move || wake())?;
        transport.live = Some(live);
        Ok(transport)
    }
    /// [`Self::try_spawn`], panicking when the thread cannot be started.
    pub fn spawn<T>(inner: T, tick: Duration, on_receive: impl Fn() + Send + 'static) -> Self
    where
        T: Transport + Send + 'static,
    {
        Self::try_spawn(inner, tick, on_receive).expect("spawn sync I/O thread")
    }

    /// Starts the worker thread; an error when the system has no thread to
    /// give (release builds abort on a panic, so a connection reports it).
    pub fn try_spawn<T>(
        inner: T,
        tick: Duration,
        on_receive: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self>
    where
        T: Transport + Send + 'static,
    {
        let max_message = inner.max_message_size();
        let (out_tx, out_rx) = mpsc::channel::<Out>();
        let (in_tx, in_rx) = mpsc::channel();
        let on_receive: Notify = Box::new(on_receive);
        let backlog = Arc::new(Backlog::default());
        let shared = backlog.clone();
        let worker = std::thread::Builder::new()
            .name("bae-sync-io".into())
            .spawn(move || run(inner, tick, out_rx, in_tx, on_receive, &shared))?;
        Ok(ThreadedTransport {
            live: None,
            tx: Some(out_tx),
            rx: in_rx,
            worker: Some(worker),
            backlog,
            max_message,
        })
    }

    /// How long messages queued by `send` have been waiting without the
    /// worker handing any of them to the inner transport; zero when nothing
    /// waits. Long means the worker is stuck in one read or write (a NAS or
    /// network that does not answer): what was sent is not on its way.
    pub fn stalled(&self) -> Duration {
        self.backlog
            .stall()
            .since
            .map_or(Duration::ZERO, |t| t.elapsed())
    }

    /// Since when the stall [`stalled`](Self::stalled) measures lasts;
    /// `None` when nothing waits.
    pub(crate) fn stall_start(&self) -> Option<Instant> {
        self.backlog.stall().since
    }

    /// Whether messages have waited at least `after`:
    /// [`stalled`](Self::stalled) `>= after` while any wait, never while
    /// none does (also for `after` zero). If so, the
    /// worker wakes the stage thread (`on_receive`) once this stall ended
    /// (it handed a message over), so a status that shows the link as stuck
    /// changes on that pump.
    pub fn stuck(&self, after: Duration) -> bool {
        let mut b = self.backlog.stall();
        let stuck = b.since.is_some_and(|t| t.elapsed() >= after);
        b.watched |= stuck;
        stuck
    }

    /// Hand the worker `out`, a message counted as `len` bytes.
    fn queue(&self, out: Out, len: usize) -> Result<(), SyncError> {
        let tx = self.tx.as_ref().ok_or(SyncError::Closed)?;
        self.backlog.queued.fetch_add(len, Ordering::AcqRel);
        {
            let mut b = self.backlog.stall();
            if b.handed >= b.queued {
                b.since = Some(Instant::now());
            }
            b.queued += 1;
        }
        tx.send(out).map_err(|_| {
            self.backlog.queued.fetch_sub(len, Ordering::AcqRel);
            let mut b = self.backlog.stall();
            b.queued -= 1;
            if b.handed >= b.queued {
                b.since = None;
            }
            SyncError::Closed
        })
    }

    /// Stop the worker once it handled everything queued (`close`: and closed
    /// the inner transport); the first error it reported that `recv` has not
    /// returned yet.
    fn finish(&mut self, close: bool) -> Result<(), SyncError> {
        // Dropping the sender ends the worker after it sent what was queued.
        if let Some(tx) = self.tx.take()
            && close
        {
            let _ = tx.send(Out::Close);
        }
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let panicked = worker.join().is_err();
        let mut first = None;
        if let Some(live) = self.live.take() {
            while let Some(r) = live.recv() {
                if let Err(e) = r {
                    first.get_or_insert(e);
                }
            }
        }
        while let Ok(r) = self.rx.try_recv() {
            if let Err(e) = r {
                first.get_or_insert(e);
            }
        }
        match first {
            Some(e) => Err(e),
            None if panicked => Err(SyncError::Closed),
            None => Ok(()),
        }
    }
}

fn run<T: Transport>(
    mut inner: T,
    tick: Duration,
    out_rx: Receiver<Out>,
    in_tx: Sender<Result<Message, SyncError>>,
    on_receive: Notify,
    backlog: &Backlog,
) {
    let mut notes = NotesCopier { seen: 0 };
    notes.sync(&inner, backlog);
    // What the documents were last said to have.
    let mut held: BTreeMap<DocKey, VersionVector> = BTreeMap::new();
    loop {
        let mut noted = false;
        let mut unstuck = false;
        // Wait for outgoing messages or the next tick.
        let mut outgoing = Vec::new();
        match out_rx.recv_timeout(tick) {
            Ok(m) => outgoing.push(m),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        outgoing.extend(out_rx.try_iter());
        for m in outgoing {
            let len = match &m {
                Out::Msg(_, len) => Some(*len),
                Out::Snapshot(..) => Some(1),
                _ => None,
            };
            match &m {
                Out::Msg(Message::Hello { versions, .. }, _) => {
                    held = versions.iter().cloned().collect();
                }
                Out::Msg(Message::Updates { doc, version, .. }, _) => {
                    held.insert(doc.clone(), version.clone());
                }
                Out::Forget(doc) => {
                    held.remove(doc);
                }
                _ => {}
            }
            let r = match m {
                Out::Msg(m, _) => inner.send(m),
                Out::Snapshot(doc, source) => match bae_model::export_in_steps(&source) {
                    Ok((data, version)) => inner.send(Message::Snapshot { doc, version, data }),
                    Err(e) => {
                        backlog.notes().last_error = Some(format!("{doc}: {e}"));
                        backlog.notes_seq.fetch_add(1, Ordering::AcqRel);
                        noted = true;
                        Ok(())
                    }
                },
                Out::HeldDocs(docs) => {
                    inner.set_held_docs(&docs);
                    Ok(())
                }
                Out::Forget(doc) => {
                    inner.forget(&doc);
                    Ok(())
                }
                Out::Close => {
                    if let Err(e) = inner.close() {
                        let _ = in_tx.send(Err(e));
                    }
                    return;
                }
            };
            if let Some(len) = len {
                noted |= notes.sync(&inner, backlog);
                backlog.queued.fetch_sub(len, Ordering::AcqRel);
                let mut b = backlog.stall();
                b.handed += 1;
                b.since = (b.handed < b.queued).then(Instant::now);
                // The stall `stuck` reported ended, also when more was
                // queued during it (a presence heartbeat at least, on a
                // stall long enough to be shown): what waits now has
                // waited only since. The woken pump does not show the
                // link as stuck, and sets its alarm for when this wait
                // would be.
                unstuck |= std::mem::take(&mut b.watched);
            }
            if let Err(e) = r {
                if in_tx.send(Err(e)).is_err() {
                    return;
                }
                on_receive();
            }
        }
        // Changed notes (a log being rewritten, or rewritten), and the end of
        // a stall someone saw, show on the next pump: the app need not pump
        // on a timer to see them. Now, not after the reads below: the first
        // read after a long stall polls the share at once, which may take a
        // while again.
        if unstuck | std::mem::take(&mut noted) {
            on_receive();
        }
        let mut got = false;
        loop {
            let r = inner.recv();
            noted |= notes.sync(&inner, backlog);
            match r {
                Ok(Some(m)) => {
                    got = true;
                    if in_tx
                        .send(Ok(m.in_small_blocks(|doc| held.get(doc).cloned())))
                        .is_err()
                    {
                        return;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    got = true;
                    let closed = matches!(e, SyncError::Closed);
                    if in_tx.send(Err(e)).is_err() || closed {
                        on_receive();
                        return;
                    }
                    break;
                }
            }
        }
        backlog.inner.store(inner.backlog(), Ordering::Release);
        // Whoever saw a backlog may be holding back for it, however short it
        // lasted (one round, the common case: one large message, the rest held
        // back). `backlog` sets the flag after it read the total, so one that
        // raced with this check is seen a round later.
        let drained = backlog.total() == 0 && backlog.watched.swap(false, Ordering::AcqRel);
        // Notes the reads changed, likewise.
        if got || drained || noted {
            on_receive();
        }
    }
}

impl Transport for ThreadedTransport {
    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        if self.tx.is_none() {
            return Err(SyncError::Closed);
        }
        check_size(&msg, self.max_message)?;
        if let Some(live) = &self.live
            && matches!(&msg, Message::Presence { .. })
        {
            return live.send(msg);
        }
        let len = msg.approx_len();
        self.queue(Out::Msg(msg, len), len)
    }

    fn send_snapshot_of(&mut self, doc: &DocKey, source: &LoroDoc) -> bool {
        self.max_message.is_none()
            && self
                .queue(Out::Snapshot(doc.clone(), source.clone()), 1)
                .is_ok()
    }

    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        match self.rx.try_recv() {
            Ok(r) => r.map(Some),
            Err(TryRecvError::Empty) => self.live.as_ref().and_then(|l| l.recv()).transpose(),
            Err(TryRecvError::Disconnected) => Err(SyncError::Closed),
        }
    }

    fn close(&mut self) -> Result<(), SyncError> {
        self.finish(true)
    }

    fn backlog(&self) -> usize {
        let total = self.backlog.total();
        if total > 0 {
            self.backlog.watched.store(true, Ordering::Release);
        }
        total
    }

    fn notes(&self) -> LinkNotes {
        self.backlog.notes().clone()
    }

    fn notes_seq(&self) -> u64 {
        self.backlog.notes_seq.load(Ordering::Acquire)
    }

    fn max_message_size(&self) -> Option<usize> {
        self.max_message
    }

    /// Handed to the inner transport in order with the messages: after what
    /// was sent before, before what is sent after and before `close`. Not
    /// counted in [`backlog`](Transport::backlog) or a stall; ignored once
    /// closed.
    fn set_held_docs(&mut self, docs: &BTreeSet<DocKey>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Out::HeldDocs(docs.clone()));
        }
    }

    fn forget(&mut self, doc: &DocKey) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Out::Forget(doc.clone()));
        }
    }
}

impl Drop for ThreadedTransport {
    fn drop(&mut self) {
        let _ = self.finish(false);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::protocol::DocKey;

    /// Takes 50 ms per message; its own backlog is whatever the test sets.
    struct Slow {
        backlog: Arc<AtomicUsize>,
    }

    impl Transport for Slow {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            std::thread::sleep(Duration::from_millis(50));
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(None)
        }

        fn backlog(&self) -> usize {
            self.backlog.load(Ordering::Acquire)
        }
    }

    /// Hands over what the test put there.
    struct Inbox(Receiver<Message>);

    impl Transport for Inbox {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(self.0.try_recv().ok())
        }
    }

    #[test]
    fn a_snapshot_of_a_document_that_has_something_comes_as_an_update() {
        use bae_model::loro::ExportMode;
        let from = LoroDoc::new();
        let insert = |key: &str| {
            from.get_map("m").insert(key, 1).unwrap();
            from.commit();
            from.oplog_vv()
        };
        let old = insert("old");
        let version = insert("new");
        let data = from.export(ExportMode::Snapshot).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut t = ThreadedTransport::spawn(Inbox(rx), Duration::from_millis(1), || {});
        let doc = DocKey::parse("root").unwrap();
        let mut receive = |has: VersionVector| {
            let hello = Message::Hello {
                protocol: 1,
                client: crate::ClientId::new("a").unwrap(),
                versions: vec![(doc.clone(), has)],
                seq: 1,
                ack: None,
            };
            t.send(hello).unwrap();
            wait_until("the hello to be sent", || t.backlog() == 0);
            let (doc, version, data) = (doc.clone(), version.clone(), data.clone());
            tx.send(Message::Snapshot { doc, version, data }).unwrap();
            let mut got = None;
            wait_until("the snapshot", || {
                got = t.recv().unwrap();
                got.is_some()
            });
            got.unwrap()
        };
        let Message::Snapshot { data: same, .. } = receive(VersionVector::new()) else {
            panic!("a snapshot is faster for an empty document");
        };
        assert_eq!(same, data);
        let Message::Updates {
            data, version: of, ..
        } = receive(old)
        else {
            panic!("imported at once");
        };
        assert_eq!(of, version);
        let to = LoroDoc::new();
        to.import(&data).unwrap();
        assert_eq!(to.get_deep_value(), from.get_deep_value());
    }

    fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_backlog_is_what_waits_in_the_queue_and_below() {
        let inner = Arc::new(AtomicUsize::new(0));
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let mut t = ThreadedTransport::spawn(
            Slow {
                backlog: inner.clone(),
            },
            Duration::from_millis(1),
            move || {
                woken.fetch_add(1, Ordering::AcqRel);
            },
        );
        assert_eq!(t.backlog(), 0);
        let msg = Message::Updates {
            doc: DocKey::parse("root").unwrap(),
            version: Default::default(),
            data: vec![0; 100_000],
        };
        for _ in 0..5 {
            t.send(msg.clone()).unwrap();
        }
        // Counted until the inner transport took them.
        assert!(t.backlog() >= 4 * 100_000, "{}", t.backlog());
        wait_until("the queue to drain", || t.backlog() == 0);
        // Let the worker finish that round (it may wake us for it).
        std::thread::sleep(Duration::from_millis(50));
        // What waits in the inner transport counts too, and once that drained
        // (after `backlog` reported it), the stage thread is woken so a
        // session that held back sends goes on.
        let before = wakes.load(Ordering::Acquire);
        inner.store(12_345, Ordering::Release);
        wait_until("the inner backlog", || t.backlog() == 12_345);
        assert_eq!(wakes.load(Ordering::Acquire), before);
        inner.store(0, Ordering::Release);
        wait_until("the wake-up", || wakes.load(Ordering::Acquire) > before);
        assert_eq!(t.backlog(), 0);
        t.close().unwrap();
    }

    /// Its notes change with every message sent; it never hands anything
    /// out.
    #[derive(Default)]
    struct Noting {
        seq: u64,
    }

    impl Transport for Noting {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            self.seq += 1;
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(None)
        }

        fn notes(&self) -> LinkNotes {
            LinkNotes {
                last_error: Some(format!("change {}", self.seq)),
                ..LinkNotes::default()
            }
        }

        fn notes_seq(&self) -> u64 {
            self.seq
        }
    }

    /// The inner transport's notes changed without anything arriving (a
    /// shared folder's log rewritten, or found not writable): the stage
    /// thread is woken, so a status showing them changes on the next pump
    /// rather than on a timer. Nothing else wakes it here.
    #[test]
    fn changed_notes_wake_the_stage_thread() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let mut t =
            ThreadedTransport::spawn(Noting::default(), Duration::from_millis(1), move || {
                woken.fetch_add(1, Ordering::AcqRel);
            });
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(wakes.load(Ordering::Acquire), 0);
        t.send(Message::SnapshotRequest {
            doc: DocKey::parse("root").unwrap(),
        })
        .unwrap();
        wait_until("the wake-up", || wakes.load(Ordering::Acquire) > 0);
        assert_eq!(t.notes().last_error.as_deref(), Some("change 1"));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(wakes.load(Ordering::Acquire), 1, "once per change");
        t.close().unwrap();
    }

    /// Its `notes_seq` moves on every receive; its notes change only on
    /// the first (a shared folder that sets the same error again on every
    /// poll while a log stays unreadable).
    #[derive(Default)]
    struct Repeating {
        seq: u64,
    }

    impl Transport for Repeating {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            self.seq += 1;
            Ok(None)
        }

        fn notes(&self) -> LinkNotes {
            LinkNotes {
                last_error: (self.seq > 0).then(|| "unreadable".to_owned()),
                ..LinkNotes::default()
            }
        }

        fn notes_seq(&self) -> u64 {
            self.seq
        }
    }

    /// Notes that changed in a receive, with nothing received, wake the
    /// stage thread too; once. The inner `notes_seq` moving again with the
    /// same notes wakes nothing, nor moves this transport's `notes_seq`: an
    /// idle app is not pumped on every poll of a folder with a log it
    /// cannot read.
    #[test]
    fn notes_changed_in_a_receive_wake_once_and_the_same_notes_never() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let mut t =
            ThreadedTransport::spawn(Repeating::default(), Duration::from_millis(1), move || {
                woken.fetch_add(1, Ordering::AcqRel);
            });
        wait_until("the wake-up", || wakes.load(Ordering::Acquire) > 0);
        assert_eq!(t.notes().last_error.as_deref(), Some("unreadable"));
        let seq = t.notes_seq();
        // Some 50 receives, each moving the inner `notes_seq`.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(wakes.load(Ordering::Acquire), 1, "once per change");
        assert_eq!(t.notes_seq(), seq);
        assert!(t.recv().unwrap().is_none());
        t.close().unwrap();
    }

    /// Its `send` tells `entered` it began, then waits for `send_go` (a
    /// write the NAS does not answer); the first `recv` after a send waits
    /// for `recv_go` (a share polled right after a long stall, slow again).
    /// Every send changes its notes if `noting`.
    struct Sticky {
        entered: Sender<()>,
        send_go: Receiver<()>,
        recv_go: Receiver<()>,
        noting: bool,
        sent: bool,
        seq: u64,
    }

    impl Transport for Sticky {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            let _ = self.entered.send(());
            let _ = self.send_go.recv();
            self.sent = true;
            self.seq += u64::from(self.noting);
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            if std::mem::take(&mut self.sent) {
                let _ = self.recv_go.recv();
            }
            Ok(None)
        }

        fn notes(&self) -> LinkNotes {
            LinkNotes {
                last_error: (self.seq > 0).then(|| format!("change {}", self.seq)),
                ..LinkNotes::default()
            }
        }

        fn notes_seq(&self) -> u64 {
            self.seq
        }
    }

    /// The end of a stall `stuck` reported, and notes a send changed, wake
    /// the stage thread once the round's sends were handed over, before the
    /// worker reads again: the first read after a long stall polls the
    /// share at once, which may take a while again (here: until the test
    /// lets it go). Woken only after that read, an app pumped only when
    /// woken would show the handed edits as unsynced, or a document being
    /// rewritten as synced, until the read returned or a heartbeat came.
    /// Also when more was queued during the stall (the usual case: a
    /// presence heartbeat is due by the time a stall is shown): that waits
    /// only since the stall ended, and is handed over in the next round,
    /// after the read; waiting until nothing waits would wake nobody
    /// before then.
    /// Once: a stall shown wakes the app when it ends, not on every later
    /// hand-over (each edit, each heartbeat) of the link.
    #[test]
    fn what_the_sends_changed_wakes_before_the_next_read() {
        for (noting, more) in [(false, false), (true, false), (false, true)] {
            let (entered_tx, entered) = mpsc::channel();
            let (send_go, send_rx) = mpsc::channel();
            let (recv_go, recv_rx) = mpsc::channel();
            let inner = Sticky {
                entered: entered_tx,
                send_go: send_rx,
                recv_go: recv_rx,
                noting,
                sent: false,
                seq: 0,
            };
            let (wake, woken) = mpsc::channel();
            let mut t = ThreadedTransport::spawn(inner, Duration::from_millis(1), move || {
                let _ = wake.send(());
            });
            // Dropped before `t`, which waits for the worker: a failure lets
            // the worker go instead of hanging.
            let (send_go, recv_go) = (send_go, recv_go);
            let msg = || Message::SnapshotRequest {
                doc: DocKey::parse("root").unwrap(),
            };
            t.send(msg()).unwrap();
            // The worker is in the send of a round that took the first
            // message alone: a second one queued now waits for the next
            // round.
            entered
                .recv_timeout(Duration::from_secs(10))
                .expect("the first send began");
            if !noting {
                wait_until("the stall", || t.stalled() >= Duration::from_millis(20));
                assert!(t.stuck(Duration::from_millis(10)));
            }
            if more {
                t.send(msg()).unwrap();
            }
            assert!(woken.try_recv().is_err());
            let released = Instant::now();
            send_go.send(()).unwrap();
            woken
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| {
                    panic!("not woken while reading (noting: {noting}, more: {more})")
                });
            if more {
                // The second message waits only since the first was handed.
                assert!(t.stall_start().is_some_and(|since| since >= released));
                recv_go.send(()).unwrap();
                send_go.send(()).unwrap();
                wait_until("the second handed over", || t.stalled() == Duration::ZERO);
            }
            assert_eq!(t.stalled(), Duration::ZERO);
            if noting {
                assert_eq!(t.notes().last_error.as_deref(), Some("change 1"));
            }
            // Nothing else wakes it while the worker waits in the read: no
            // message, no notes changed, and the stall's end was taken.
            assert!(
                woken.recv_timeout(Duration::from_millis(200)).is_err(),
                "woken again (noting: {noting}, more: {more})"
            );
            recv_go.send(()).unwrap();
            t.close().unwrap();
        }
    }

    /// Hands out one `Hello` (a peer that has nothing), takes 30 ms per
    /// message, never has a backlog of its own (a shared folder): records the
    /// documents of the data it was sent.
    struct Folder {
        hello: Option<Message>,
        data: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl Transport for Folder {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            std::thread::sleep(Duration::from_millis(30));
            if let Message::Updates { doc, .. } = msg {
                self.data.lock().unwrap().push(doc.to_string());
            }
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(self.hello.take())
        }
    }

    /// A session that held back documents for the queue (`max_backlog`) and
    /// is pumped only when woken goes on once the queue drained, also when
    /// the worker took everything in one round, so the backlog never lasted
    /// a whole round (the common case: one large document, then the rest
    /// held back). The rest used to wait for some unrelated pump.
    #[test]
    fn a_session_held_back_by_the_queue_is_woken_when_it_drained() {
        use crate::{ClientId, MemDocs, SessionConfig, SyncSession};
        use bae_model::loro::{ExportMode, LoroDoc};

        let mut docs = MemDocs::new();
        let names = ["a", "b", "c"];
        for (i, name) in names.into_iter().enumerate() {
            let d = LoroDoc::new();
            let value: String = (0..4000)
                .map(|j| char::from(b'a' + ((i * 7 + j * 13) % 26) as u8))
                .collect();
            d.get_map("m").insert("v", value).unwrap();
            d.commit();
            docs.load(
                DocKey::parse(name).unwrap(),
                &d.export(ExportMode::Snapshot).unwrap(),
            )
            .unwrap();
        }
        let data = Arc::new(std::sync::Mutex::new(Vec::new()));
        let folder = Folder {
            hello: Some(Message::hello(ClientId::new("folder").unwrap(), Vec::new())),
            data: data.clone(),
        };
        let (wake, woken) = mpsc::channel();
        let mut t = ThreadedTransport::spawn(folder, Duration::from_millis(1), move || {
            let _ = wake.send(());
        });
        let mut config = SessionConfig::new(ClientId::new("app").unwrap());
        config.hello_interval = None;
        config.max_backlog = Some(1000);
        let mut session = SyncSession::new(config);
        session.pump(&mut docs, &mut t).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        // Pumped only when woken.
        while data.lock().unwrap().len() < names.len() {
            match woken.recv_timeout(Duration::from_millis(10)) {
                Ok(()) => {
                    session.pump(&mut docs, &mut t).unwrap();
                }
                Err(_) => assert!(
                    Instant::now() < deadline,
                    "not woken; sent {:?}, held back {} times",
                    data.lock().unwrap(),
                    session.stats().held_back
                ),
            }
        }
        assert!(session.stats().held_back >= 2, "{:?}", session.stats());
        t.close().unwrap();
        assert_eq!(data.lock().unwrap().len(), names.len());
    }

    /// Takes messages up to 1000 bytes and fails larger ones, as a hub link
    /// does; records what it got.
    struct Capped {
        got: Arc<std::sync::Mutex<Vec<usize>>>,
    }

    impl Transport for Capped {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            check_size(&msg, self.max_message_size())?;
            self.got.lock().unwrap().push(msg.encoded_len());
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(None)
        }

        fn max_message_size(&self) -> Option<usize> {
            Some(1000)
        }
    }

    /// A message over the inner transport's limit is refused by `send` at
    /// once and nothing is queued: it used to be queued, fail on the worker
    /// and come back through `recv` as a link error, so the link was dropped
    /// and, after the reconnect, the same message failed again.
    #[test]
    fn a_message_over_the_limit_fails_at_once_and_the_link_goes_on() {
        let got = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut t =
            ThreadedTransport::spawn(Capped { got: got.clone() }, Duration::from_millis(1), || {});
        assert_eq!(t.max_message_size(), Some(1000));
        let msg = |len| Message::Updates {
            doc: DocKey::parse("root").unwrap(),
            version: Default::default(),
            data: vec![0; len],
        };
        let big = msg(2000);
        let size = big.encoded_len();
        match t.send(big) {
            Err(SyncError::MessageTooLarge { doc, size: s, max }) => {
                assert_eq!(doc, Some(DocKey::parse("root").unwrap()));
                assert_eq!((s, max), (size, 1000));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(t.backlog(), 0);
        assert_eq!(t.stalled(), Duration::ZERO);
        // The link goes on.
        t.send(msg(500)).unwrap();
        wait_until("the small message", || got.lock().unwrap().len() == 1);
        std::thread::sleep(Duration::from_millis(20));
        assert!(t.recv().unwrap().is_none());
        t.close().unwrap();
        assert_eq!(got.lock().unwrap().len(), 1);
    }

    /// Holds its first message until `go`, and keeps all it was sent.
    struct Gated {
        go: Option<Receiver<()>>,
        got: Arc<Mutex<Vec<Message>>>,
    }

    impl Transport for Gated {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            if let Some(go) = self.go.take() {
                go.recv().unwrap();
            }
            self.got.lock().unwrap().push(msg);
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(None)
        }
    }

    /// A snapshot is exported by the worker when its turn comes: it counts as
    /// waiting until then, holds the edits made meanwhile (so never less than
    /// what was sent before it), and `close` waits for it. A link with a
    /// message limit takes none.
    #[test]
    fn a_snapshot_is_exported_on_the_worker_in_its_turn() {
        let (go, wait) = mpsc::channel();
        let got = Arc::new(Mutex::new(Vec::new()));
        let gated = Gated {
            go: Some(wait),
            got: got.clone(),
        };
        let mut t = ThreadedTransport::spawn(gated, Duration::from_millis(1), || {});
        let (key, doc) = (DocKey::parse("root").unwrap(), LoroDoc::new());
        let edit = |value: i64| {
            doc.get_map("m").insert("v", value).unwrap();
            doc.commit();
            doc.oplog_vv()
        };
        let version = edit(1);
        t.send(Message::Updates {
            doc: key.clone(),
            version,
            data: Vec::new(),
        })
        .unwrap();
        assert!(t.send_snapshot_of(&key, &doc));
        let version = edit(2);
        assert!(t.backlog() > 0 && t.stalled() > Duration::ZERO);
        go.send(()).unwrap();
        t.close().unwrap();
        let got = got.lock().unwrap();
        let [
            Message::Updates { .. },
            Message::Snapshot {
                version: v, data, ..
            },
        ] = &got[..]
        else {
            panic!("{got:?}")
        };
        assert_eq!(*v, version);
        let read = LoroDoc::new();
        read.import(data).unwrap();
        assert_eq!(read.get_deep_value(), doc.get_deep_value());

        let mut capped = ThreadedTransport::spawn(
            Capped {
                got: Default::default(),
            },
            Duration::from_millis(1),
            || {},
        );
        assert!(!capped.send_snapshot_of(&key, &doc));
    }

    /// Logs what reaches it, in order. The first `set_held_docs` tells
    /// `entered` and then waits for `go` (a slow folder).
    struct InOrder {
        log: Arc<Mutex<Vec<String>>>,
        entered: Sender<()>,
        go: Option<Receiver<()>>,
    }

    impl Transport for InOrder {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            let doc = msg.doc().map_or("", DocKey::as_str).to_owned();
            self.log.lock().unwrap().push(format!("send {doc}"));
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(None)
        }

        fn close(&mut self) -> Result<(), SyncError> {
            self.log.lock().unwrap().push("close".into());
            Ok(())
        }

        fn set_held_docs(&mut self, docs: &BTreeSet<DocKey>) {
            let _ = self.entered.send(());
            if let Some(go) = self.go.take() {
                let _ = go.recv();
            }
            let names: Vec<&str> = docs.iter().map(DocKey::as_str).collect();
            self.log
                .lock()
                .unwrap()
                .push(format!("held {}", names.join(",")));
        }
    }

    /// The documents the session holds reach the inner transport in order
    /// with the messages: after what was sent before, before what is sent
    /// after, and before `close` (`Connection::close` gives them before its
    /// last pump, so a shared folder closes knowing them). They are no
    /// message: while the worker is in a slow `set_held_docs`, nothing
    /// counts as waiting (backlog, stall). Given after `close`, they are
    /// ignored.
    #[test]
    fn held_docs_reach_the_inner_transport_in_order_with_the_messages() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered) = mpsc::channel();
        let (go, go_rx) = mpsc::channel();
        let inner = InOrder {
            log: log.clone(),
            entered: entered_tx,
            go: Some(go_rx),
        };
        let mut t = ThreadedTransport::spawn(inner, Duration::from_millis(1), || {});
        let docs = |names: &[&str]| -> BTreeSet<DocKey> {
            names.iter().map(|n| DocKey::parse(n).unwrap()).collect()
        };
        let request = |doc: &str| Message::SnapshotRequest {
            doc: DocKey::parse(doc).unwrap(),
        };
        t.set_held_docs(&docs(&["root"]));
        entered
            .recv_timeout(Duration::from_secs(20))
            .expect("the worker took the documents");
        assert_eq!(t.backlog(), 0);
        assert_eq!(t.stalled(), Duration::ZERO);
        assert!(!t.stuck(Duration::ZERO));
        go.send(()).unwrap();
        t.send(request("root")).unwrap();
        t.set_held_docs(&docs(&["anim/a", "root"]));
        t.send(request("anim/a")).unwrap();
        t.close().unwrap();
        t.set_held_docs(&docs(&["root"]));
        assert_eq!(
            *log.lock().unwrap(),
            [
                "held root",
                "send root",
                "held anim/a,root",
                "send anim/a",
                "close"
            ]
        );
    }
}

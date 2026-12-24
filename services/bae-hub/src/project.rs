//! One open project: a [`Relay`] on its own thread, with the project's directory
//! attached as a peer for persistence.
//!
//! The directory uses the shared-folder format of `bae-sync` (`docs/spec/sync.md`
//! §4): the hub is client `hub` and appends to `updates/<doc>/hub.log`, compacted
//! into a snapshot when it grows, unless that snapshot is larger than a log
//! record (`ProjectStatus::not_compacted`: the log keeps growing). On start the
//! relay reads it back through the same transport, so loading, saving and crash
//! repair are `bae-sync`'s code.
//! Like any shared-folder peer it is written at most every few hundred
//! milliseconds (`HubConfig::store_send_interval`, 300 ms). While clients are
//! connected that is what a crash can lose beyond what was already written
//! (they upload it again when they reconnect); what was held back is handed to
//! the directory as soon as the last client leaves, and before the relay
//! closes. What the directory does not save (`LinkNotes::not_written`: a log
//! being rewritten, too large, or written by a newer version) is logged, also
//! at unload, from its notes after the close (`RelayThread::report_closed`).
//!
//! Client connections are non-blocking WebSockets ([`bae_sync::HubTransport`]);
//! the relay thread polls them. It polls every `active_tick` (1 ms) right after
//! traffic and backs off to `quiet_tick` (10 ms) while they are quiet, so an
//! idle hub barely wakes up and an edit is forwarded within a few milliseconds.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use bae_sync::{
    ClientId, DirConfig, DirTransport, DocKey, DocSet, HubLimits, LinkNotes, NotWritten,
    PeerHandle, Relay, SessionConfig, SyncError, ThreadedTransport, Transport,
};

use crate::config::{Access, HubConfig};
use crate::error::HubError;

/// The hub's own client ID: in its `Hello`s and as the name of its logs.
pub const HUB_CLIENT: &str = "hub";

/// How long loading the project directory may take before connections are
/// accepted anyway (they then upload what the hub has not read yet; harmless).
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Nobody else writes to the hub's project directories, so the directory is only
/// re-read rarely (the first read on open is immediate).
const STORE_POLL: Duration = Duration::from_secs(60);
const STORE_TICK: Duration = Duration::from_millis(250);
/// Wait this long before reopening a project directory that failed.
const STORE_RETRY: Duration = Duration::from_secs(5);
/// How long a shutdown waits for the clients to answer that the hub is going
/// away (`Relay::start_closing`), reading what they sent until they do.
/// Clients answer within a round trip; one that does not (a dead link) is
/// dropped after this, as before. Projects shut down side by side, so this
/// bounds the whole shutdown, well within a container's stop timeout.
const CLIENTS_CLOSE_WAIT: Duration = Duration::from_secs(2);

/// Identifies a project on the hub; also its directory name. 1-64 ASCII letters,
/// digits, `_` and `-`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectId(Arc<str>);

impl ProjectId {
    pub fn new(s: &str) -> Result<Self, HubError> {
        let ok = !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if ok {
            Ok(ProjectId(Arc::from(s)))
        } else {
            Err(HubError::InvalidProjectId(s.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Debug for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ProjectId({})", self.0)
    }
}

/// Who is behind a connection (for logs and the status API).
#[derive(Clone, Debug)]
pub(crate) struct PeerInfo {
    pub token: Arc<str>,
    pub access: Access,
    pub addr: SocketAddr,
    pub connected: SystemTime,
    /// The largest message the client said it takes
    /// (`x-bae-max-incoming`); `None` for an older build. For the warning
    /// about a document that does not fit ([`too_large_hint`]).
    pub max_incoming: Option<usize>,
}

/// A connected client, as shown by the status API.
#[derive(Clone, Debug, serde::Serialize)]
pub struct PeerStatus {
    /// The client ID from its `Hello` (absent until it said hello).
    pub client: Option<String>,
    /// Name of the token it used.
    pub token: String,
    pub access: Access,
    pub addr: String,
    /// Unix milliseconds.
    pub connected_ms: u64,
    /// The largest message the client said it takes in the handshake
    /// (`x-bae-max-incoming`; the hub sends it at most this much in one
    /// message); `null` for an older build.
    pub max_incoming: Option<u64>,
}

/// Snapshot of a project's state, refreshed after every pump.
#[derive(Clone, Debug, Default)]
pub(crate) struct ProjectStatus {
    pub peers: Vec<PeerStatus>,
    pub docs: usize,
    /// The project directory is attached (edits are being saved).
    pub store_ok: bool,
    /// Documents whose edits are relayed but not saved (spec 4.3): the hub's
    /// own log of them in the project directory is of a newer format version
    /// (a newer bae-hub ran on this data directory, then this older one), is
    /// being rewritten from a snapshot, or needs a rewrite from a snapshot
    /// larger than a log record ([`StoreNotes`]).
    pub not_saved: Vec<String>,
    /// Documents whose log is saved but not compacted: their snapshot is
    /// larger than a log record, so the log keeps growing with edits. One
    /// also in `not_saved` (its log fell behind, `Rewriting`) is not saved
    /// until its log is rewritten; if the snapshot to rewrite it with does
    /// not fit either, it leaves this list (`TooLarge`).
    pub not_compacted: Vec<String>,
    /// Set while nobody is connected.
    pub idle_since: Option<Instant>,
    pub messages_received: u64,
    pub messages_sent: u64,
}

enum Event {
    Wake,
    Connect {
        transport: Box<dyn Transport + Send>,
        info: PeerInfo,
        reply: mpsc::Sender<PeerHandle>,
    },
    Shutdown,
}

/// Wakes the relay thread; repeated wakes before it runs collapse into one.
#[derive(Clone)]
struct Waker {
    events: mpsc::Sender<Event>,
    pending: Arc<AtomicBool>,
}

impl Waker {
    fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.events.send(Event::Wake);
        }
    }
}

/// Polling intervals of a relay thread.
#[derive(Clone, Copy, Debug)]
struct Ticks {
    active: Duration,
    quiet: Duration,
    empty: Duration,
}

/// Handle to a running project relay.
pub(crate) struct Project {
    id: ProjectId,
    events: mpsc::Sender<Event>,
    status: Arc<Mutex<ProjectStatus>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Project {
    /// Start the relay for the project directory `dir` (which must exist) and
    /// wait until what it holds is loaded. Blocks.
    pub fn open(id: ProjectId, dir: PathBuf, config: &HubConfig) -> Result<Arc<Project>, HubError> {
        let (ctx, events, status) = RelayThread::new(id.clone(), dir, config);
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(format!("hub-{id}"))
            .spawn(move || ctx.run(ready_tx))
            .map_err(HubError::Network)?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Arc::new(Project {
                id,
                events,
                status,
                thread: Mutex::new(Some(thread)),
            })),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(HubError::ProjectClosed(id.to_string()))
            }
        }
    }

    pub fn id(&self) -> &ProjectId {
        &self.id
    }

    /// Attach a client connection to the relay. Blocks until the relay took it.
    pub fn connect(
        &self,
        transport: Box<dyn Transport + Send>,
        info: PeerInfo,
    ) -> Result<PeerHandle, HubError> {
        let (reply, rx) = mpsc::channel();
        self.events
            .send(Event::Connect {
                transport,
                info,
                reply,
            })
            .map_err(|_| HubError::ProjectClosed(self.id.to_string()))?;
        rx.recv()
            .map_err(|_| HubError::ProjectClosed(self.id.to_string()))
    }

    pub fn status(&self) -> ProjectStatus {
        self.status.lock().expect("status lock").clone()
    }

    /// The relay thread is still running.
    pub fn is_running(&self) -> bool {
        self.thread
            .lock()
            .expect("thread lock")
            .as_ref()
            .is_some_and(|t| !t.is_finished())
    }

    /// Stop the relay and wait for it: a final pump, then every connection is
    /// closed and everything queued for the project directory is handed to
    /// it; what it did not save is logged.
    pub fn shutdown(&self) {
        self.begin_shutdown();
        self.wait_stopped();
    }

    /// Ask the relay to stop; it finishes on its own thread (see
    /// [`shutdown`](Self::shutdown)).
    pub fn begin_shutdown(&self) {
        let _ = self.events.send(Event::Shutdown);
    }

    /// Wait for the relay thread to end.
    pub fn wait_stopped(&self) {
        let thread = self.thread.lock().expect("thread lock").take();
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}

struct RelayThread {
    id: ProjectId,
    dir: PathBuf,
    ticks: Ticks,
    store_send_interval: Duration,
    /// Flow control of client sessions (`HubConfig::limits`).
    client_backlog: usize,
    /// The largest message sent to clients (`HubConfig::limits`), for the
    /// warning about a document that does not fit ([`too_large_hint`]).
    max_message: usize,
    rx: mpsc::Receiver<Event>,
    waker: Waker,
    status: Arc<Mutex<ProjectStatus>>,
    /// Tests: settings of the project directory's `DirTransport` instead of
    /// [`store_dir_config`] (smaller record limits).
    #[cfg(test)]
    test_store_config: Option<DirConfig>,
    /// Tests: how long after its link failed the project directory is
    /// reopened, instead of [`STORE_RETRY`].
    #[cfg(test)]
    test_store_retry: Option<Duration>,
}

fn hub_client() -> ClientId {
    ClientId::new(HUB_CLIENT).expect("valid client ID")
}

/// Settings of the project directory's `DirTransport`.
fn store_dir_config() -> DirConfig {
    DirConfig {
        poll_interval: STORE_POLL,
        watch: false,
        // The cleanup of departed clients (spec 4.7) is off by default. A
        // project directory of the hub normally holds only the hub's own logs,
        // so here it only removes temporary files its crashes left; a
        // shared-folder project copied in has other clients' logs, which
        // nobody writes to any more and which go once the hub's logs hold
        // them. The open question that keeps it off elsewhere, how file locks
        // behave on NAS shares, does not arise: no other client runs on this
        // directory.
        inactive_after: Some(DirConfig::RECOMMENDED_INACTIVE_AFTER),
        ..DirConfig::default()
    }
}

fn open_store(
    dir: &Path,
    config: DirConfig,
    waker: &Waker,
) -> Result<ThreadedTransport, SyncError> {
    let store = DirTransport::open(dir, hub_client(), config)?;
    let waker = waker.clone();
    Ok(ThreadedTransport::spawn(store, STORE_TICK, move || {
        waker.wake()
    }))
}

/// What the project directory's link works around (`Transport::notes`), as
/// far as the hub reports it.
#[derive(Default)]
struct StoreNotes {
    /// The link and the `notes_seq` copied last.
    seen: Option<(PeerHandle, u64)>,
    /// Documents whose edits are not saved, and why
    /// (`LinkNotes::not_written`).
    not_saved: Vec<(DocKey, NotWritten)>,
    /// Documents whose log is not compacted (`LinkNotes::not_compacted`).
    not_compacted: Vec<DocKey>,
}

impl StoreNotes {
    /// Look at the store's notes if they changed; warn once about each
    /// document that is newly listed, or listed for another reason (a
    /// document that leaves the list and comes back is warned about again):
    ///
    /// - Its own log is of a newer format version (a newer bae-hub ran on
    ///   this data directory): the hub leaves it as it is, relays the
    ///   document's edits between clients, but saves none of them (clients
    ///   keep theirs and send them again after a restart). Refusing to open
    ///   the project instead would stop every other document too; a warning
    ///   at load (and in `/v1/projects`, `not_saved`) tells the admin to run
    ///   the newer hub again.
    /// - Its log lacks edits (deleted, cut short or replaced underneath the
    ///   hub) and is being rewritten from a snapshot: until then its edits
    ///   are not saved. An info line follows once it was rewritten.
    /// - That snapshot is larger than a log record, or an update to write
    ///   was (several edits written together, the catch-up after the store
    ///   link reopened, or edits the store wrote sent again together with
    ///   new ones after its late answer to the relay's `Hello`; the
    ///   snapshot holds that update, so none is asked for): its edits are
    ///   relayed but not saved for as long as the project directory's link
    ///   lasts (unless a snapshot that fits comes after all: an info line
    ///   then says it was rewritten).
    /// - Not compacted: its snapshot is larger than a log record, so its log
    ///   is saved but keeps growing with edits.
    ///
    /// A new link (the project directory reopened after its link failed)
    /// reports its own state: its notes are not compared with the failed
    /// link's, so nothing on it counts as rewritten before it rewrote it
    /// (it starts with empty notes), and what it lists is warned about
    /// again.
    fn check(&mut self, project: &ProjectId, relay: &Relay, store: Option<PeerHandle>) {
        let Some(handle) = store else {
            return;
        };
        let Some(seq) = relay.peer_notes_seq(handle) else {
            return;
        };
        if self.seen == Some((handle, seq)) {
            return;
        }
        let Some((seq, notes)) = relay.peer_notes(handle) else {
            return;
        };
        self.link(handle);
        self.seen = Some((handle, seq));
        self.warn_not_saved(project, &notes);
        self.update(project, notes);
    }

    /// The project directory's link `handle` closed, and its notes `after`
    /// as they were then (`Relay::close_peer_with_notes`): the info line for
    /// logs its last writes rewrote, and a warning about documents they
    /// found not compacted. What it did not write is not warned about here:
    /// the close failed then, and `RelayThread::report_closed` reports it.
    /// [`check`](Self::check) saw the link in an earlier round (the store
    /// is not reopened in the round that unloads the project); if it had
    /// not, the link would not be compared with a failed one before it.
    fn closed(&mut self, project: &ProjectId, handle: PeerHandle, after: &LinkNotes) {
        self.link(handle);
        self.update(project, after.clone());
    }

    /// The notes about to be taken are of link `handle`: if the lists are of
    /// another link (a failed one), forget them, so nothing on this one
    /// counts as rewritten, and what it lists is warned about again.
    fn link(&mut self, handle: PeerHandle) {
        if self.seen.is_none_or(|(seen, _)| seen != handle) {
            self.not_saved.clear();
            self.not_compacted.clear();
        }
    }

    /// Warn about the documents of `notes` newly not saved, or not saved
    /// for another reason ([`check`](Self::check)).
    fn warn_not_saved(&self, project: &ProjectId, notes: &LinkNotes) {
        let listed = |list: &[(DocKey, NotWritten)], doc: &DocKey, why: &NotWritten| {
            list.iter()
                .any(|(d, w)| d == doc && std::mem::discriminant(w) == std::mem::discriminant(why))
        };
        let (mut newer, mut too_large, mut rewriting, mut other) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (doc, why) in &notes.not_written {
            if listed(&self.not_saved, doc, why) {
                continue;
            }
            match why {
                NotWritten::NewerFormat { .. } => newer.push(doc),
                NotWritten::TooLarge { .. } => too_large.push((doc, why)),
                NotWritten::Rewriting => rewriting.push(doc),
                _ => other.push((doc, why)),
            }
        }
        let described = |list: &[(&DocKey, &NotWritten)]| -> Vec<String> {
            list.iter().map(|(doc, why)| describe(doc, why)).collect()
        };
        let named =
            |list: &[&DocKey]| -> Vec<String> { list.iter().map(|d| d.to_string()).collect() };
        if !other.is_empty() {
            let docs: Vec<&DocKey> = other.iter().map(|(d, _)| *d).collect();
            tracing::warn!(
                project = %project,
                docs = ?described(&other),
                error = error_about(notes, &docs),
                "the hub's own log of these documents is not written: their edits are relayed \
                 but not saved"
            );
        }
        if !newer.is_empty() {
            tracing::warn!(
                project = %project,
                docs = ?named(&newer),
                error = error_about(notes, &newer),
                "the hub's own log of these documents is of a newer format version (a newer \
                 bae-hub ran on this data directory): their edits are relayed but not saved; \
                 run the newer bae-hub again"
            );
        }
        if !rewriting.is_empty() {
            tracing::warn!(
                project = %project,
                docs = ?named(&rewriting),
                error = error_about(notes, &rewriting),
                "the hub's own log of these documents lacks edits (it was deleted, cut short or \
                 replaced) and is being rewritten from a snapshot; until then their edits are not \
                 saved"
            );
        }
        if !too_large.is_empty() {
            let docs: Vec<&DocKey> = too_large.iter().map(|(d, _)| *d).collect();
            tracing::warn!(
                project = %project,
                docs = ?described(&too_large),
                error = error_about(notes, &docs),
                "the hub's own log of these documents lacks edits, and the snapshot to rewrite \
                 it with is larger than a log record (1 GiB; this version cannot split one into \
                 several records): their edits are relayed but not saved"
            );
        }
    }

    /// Take `notes` (of the same link) as the store's: the info line for
    /// documents whose log lacked edits and was rewritten since (they left
    /// the list: on one link, a log of a newer format never does), and a
    /// warning about documents newly not compacted.
    fn update(&mut self, project: &ProjectId, notes: LinkNotes) {
        let rewritten: Vec<String> = self
            .not_saved
            .iter()
            .filter(|(doc, why)| {
                matches!(why, NotWritten::Rewriting | NotWritten::TooLarge { .. })
                    && !notes.not_written.iter().any(|(d, _)| d == doc)
            })
            .map(|(doc, _)| doc.to_string())
            .collect();
        if !rewritten.is_empty() {
            tracing::info!(
                project = %project,
                docs = ?rewritten,
                "the hub's own log of these documents was rewritten: their edits are saved again"
            );
        }
        let not_compacted: Vec<&DocKey> = notes
            .not_compacted
            .iter()
            .filter(|doc| !self.not_compacted.contains(doc))
            .collect();
        if !not_compacted.is_empty() {
            let docs: Vec<String> = not_compacted.iter().map(|d| d.to_string()).collect();
            tracing::warn!(
                project = %project,
                docs = ?docs,
                error = error_about(&notes, &not_compacted),
                "the snapshot of these documents is larger than a log record (1 GiB; this \
                 version cannot split one into several records): their logs are saved but not \
                 compacted, and keep growing with edits"
            );
        }
        self.not_saved = notes.not_written;
        self.not_compacted = notes.not_compacted;
    }
}

/// The store's `last_error` if it is about one of `docs` (it names the
/// hub's log of one of them), for a warning about them; otherwise nothing.
/// It is the link's last problem, kept until another replaces it: by the
/// time a warning lists a document it may be about another one (one check
/// takes several changes at once), or about none in particular, and a log
/// deleted or cut short underneath the hub sets none.
fn error_about<'a>(notes: &'a LinkNotes, docs: &[&DocKey]) -> &'a str {
    let Some(error) = notes.last_error.as_deref() else {
        return "";
    };
    // Compared with `/` for every separator: a path built as
    // `DirTransport::log_path` builds it keeps a nested sublayer's `/` on
    // Windows too (`updates\anim/a\hub.log`), one the first scan found
    // walking the directory has `\` between all its components there
    // (`updates\anim\a\hub.log`, the warning at load about a newer log).
    let slashed = error.replace('\\', "/");
    let about = docs.iter().any(|doc| {
        // The layout of `DirTransport::log_path`: `updates/<doc>/<client>.log`.
        slashed.contains(&format!("/updates/{}/{HUB_CLIENT}.log", doc.as_str()))
    });
    if about { error } else { "" }
}

/// `doc` and why its edits are not saved, for logs.
fn describe(doc: &DocKey, why: &NotWritten) -> String {
    match why {
        NotWritten::NewerFormat { version } => {
            format!("{doc} (its log is of a newer format version, {version})")
        }
        NotWritten::TooLarge { size: bytes } => format!(
            "{doc} (the snapshot to rewrite its log with is at least {}, larger than a log record)",
            size(usize::try_from(*bytes).unwrap_or(usize::MAX))
        ),
        NotWritten::Rewriting => format!("{doc} (its log lacks edits and was not rewritten yet)"),
        NotWritten::SameFiles => format!(
            "{doc} (its log would be the same file as the log of another document whose name \
             differs only in case or Unicode form)"
        ),
        other => format!("{doc} ({other:?})"),
    }
}

/// What helps with a document that does not fit in one message to a client,
/// for the hub's warning: `len` is the message's size and `max` the limit it
/// was over (`SyncError::MessageTooLarge`), `hub_max` the hub's own
/// `max_message` (`max_message_mib`), `client` what the client said it takes
/// (`x-bae-max-incoming`, [`PeerInfo::max_incoming`]; `None` for an older
/// build, which takes what the hub sends). A link sends at most the smaller
/// of `hub_max` and `client`, so the hint says which of the two is below
/// `len` (or both), and by how much to raise it. Above 256 MiB (what clients
/// take by default; `HubConfig::validate` refuses more for the hub) nothing
/// helps: what does not fit is every op of the document the client lacks
/// (`SyncSession` sends Loro updates, not the current state), so deleting
/// content does not help, it adds ops; for a layer, only new layers with a
/// shorter history do.
fn too_large_hint(
    doc: &DocKey,
    len: usize,
    max: usize,
    hub_max: usize,
    client: Option<usize>,
) -> String {
    let most = HubLimits::default().max_incoming;
    if len > most {
        return if *doc == DocKey::History {
            format!(
                "{} is the most the hub sends in one message (max_message_mib cannot be set \
                 higher), so the project's version history cannot sync through the hub to \
                 this client; deleting versions does not help (what does not fit is its edit \
                 history)",
                size(most)
            )
        } else {
            format!(
                "{} is the most the hub sends in one message (max_message_mib cannot be set \
                 higher), so the layer cannot sync through the hub; deleting content from it \
                 does not help (what does not fit is its edit history, not its current \
                 size): move the content into new, smaller layers",
                size(most)
            )
        };
    }
    let need = len.div_ceil(1 << 20);
    let hub_short = hub_max < len;
    match client.filter(|c| *c < len) {
        Some(c) if hub_short => format!(
            "max_message_mib in [limits] is {} and the client takes at most {} per message \
             (its own setting); only raising both, to {need} MiB or more, lets it sync",
            size(hub_max),
            size(c)
        ),
        Some(c) => format!(
            "the client takes at most {} per message, which is its own setting; raising \
             max_message_mib does not help",
            size(c)
        ),
        None if hub_short => format!(
            "max_message_mib in [limits] is {}; raising it to {need} or more lets it sync",
            size(hub_max)
        ),
        None => format!("the link takes at most {} per message", size(max)),
    }
}

/// `n` bytes for logs, in the largest unit (MiB, KiB) it has a whole one
/// of, so a small limit does not read as "0.00 MiB".
fn size(n: usize) -> String {
    let (unit, name) = if n < 1 << 10 {
        return format!("{n} bytes");
    } else if n < 1 << 20 {
        (1 << 10, "KiB")
    } else {
        (1 << 20, "MiB")
    };
    if n.is_multiple_of(unit) {
        format!("{} {name}", n / unit)
    } else {
        format!("{:.2} {name}", n as f64 / unit as f64)
    }
}

/// Session settings for a client connection: flow control at the
/// connection's `max_backlog` (`HubConfig::limits`).
fn client_config(relay: &Relay, max_backlog: usize) -> SessionConfig {
    let mut config = relay.peer_config();
    config.max_backlog = Some(max_backlog);
    config
}

/// Session settings for the project directory as a relay peer.
fn store_config(relay: &Relay, send_interval: Duration) -> SessionConfig {
    let mut config = relay.peer_config();
    config.min_send_interval = send_interval;
    // The directory never loses what it was given, so no periodic `Hello` is
    // needed to repair it (spec 4.5). The first one still goes out at once, and
    // `load` waits for the directory's answer.
    config.hello_interval = None;
    config
}

enum Load {
    Done,
    TimedOut,
    StoreFailed(SyncError),
    Shutdown,
}

/// A relay whose project directory is connected and loaded (or still
/// loading, after `LOAD_TIMEOUT`).
struct Started {
    relay: Relay,
    store: PeerHandle,
    notes: StoreNotes,
}

impl RelayThread {
    /// The relay thread of the project directory `dir`, the sender of its
    /// events and its status.
    fn new(
        id: ProjectId,
        dir: PathBuf,
        config: &HubConfig,
    ) -> (RelayThread, mpsc::Sender<Event>, Arc<Mutex<ProjectStatus>>) {
        let (events, rx) = mpsc::channel();
        let waker = Waker {
            events: events.clone(),
            pending: Arc::new(AtomicBool::new(false)),
        };
        let status = Arc::new(Mutex::new(ProjectStatus::default()));
        let thread = RelayThread {
            id,
            dir,
            ticks: Ticks {
                active: config.active_tick,
                quiet: config.quiet_tick.max(config.active_tick),
                empty: config.empty_tick,
            },
            store_send_interval: config.store_send_interval,
            client_backlog: config.limits.max_backlog,
            max_message: config.limits.max_message,
            rx,
            waker,
            status: status.clone(),
            #[cfg(test)]
            test_store_config: None,
            #[cfg(test)]
            test_store_retry: None,
        };
        (thread, events, status)
    }

    /// Settings of the project directory's `DirTransport`.
    fn dir_config(&self) -> DirConfig {
        #[cfg(test)]
        if let Some(config) = &self.test_store_config {
            return config.clone();
        }
        store_dir_config()
    }

    /// How long after its link failed the project directory is reopened.
    fn store_retry(&self) -> Duration {
        #[cfg(test)]
        if let Some(retry) = self.test_store_retry {
            return retry;
        }
        STORE_RETRY
    }

    fn run(self, ready: mpsc::Sender<Result<(), HubError>>) {
        let started = match self.start() {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        if ready.send(Ok(())).is_err() {
            return;
        }
        self.serve(started.relay, Some(started.store), started.notes);
    }

    /// Connect the project directory and load what it holds; warn about
    /// documents it will not write (before the project is ready). `None`:
    /// shut down while loading.
    fn start(&self) -> Result<Option<Started>, HubError> {
        let mut relay = Relay::new(hub_client());
        let store = open_store(&self.dir, self.dir_config(), &self.waker)?;
        let store_handle = relay.connect_with(
            Box::new(store),
            store_config(&relay, self.store_send_interval),
        );
        let started = Instant::now();
        let mut store_notes = StoreNotes::default();
        match self.load(&mut relay, store_handle, LOAD_TIMEOUT) {
            Load::Done => {
                tracing::info!(
                    project = %self.id,
                    docs = relay.docs().doc_keys().len(),
                    ms = started.elapsed().as_millis() as u64,
                    "project loaded"
                );
                // The directory's first scan is done: a log it will not
                // write is known now.
                store_notes.check(&self.id, &relay, Some(store_handle));
            }
            Load::TimedOut => tracing::warn!(
                project = %self.id,
                "project still loading; accepting connections anyway"
            ),
            Load::StoreFailed(e) => return Err(e.into()),
            Load::Shutdown => return Ok(None),
        }
        Ok(Some(Started {
            relay,
            store: store_handle,
            notes: store_notes,
        }))
    }

    /// Pump until the project directory has delivered everything it holds (its
    /// `Hello` comes after all of its records), for at most `timeout`. A log
    /// that another program keeps open all that time fails it: clients would
    /// get the project without the edits in it, and think it is all there. They
    /// try again by themselves.
    fn load(&self, relay: &mut Relay, store: PeerHandle, timeout: Duration) -> Load {
        let deadline = Instant::now() + timeout;
        loop {
            self.waker.pending.store(false, Ordering::Release);
            let out = relay.pump();
            if let Some((_, e)) = out.disconnected.into_iter().find(|(h, _)| *h == store) {
                return Load::StoreFailed(e);
            }
            if relay
                .peers()
                .iter()
                .any(|(h, client)| *h == store && client.is_some())
            {
                return Load::Done;
            }
            if Instant::now() >= deadline {
                let unread = relay.peer_notes(store).map(|(_, n)| n.unread);
                return match unread.unwrap_or_default().first() {
                    Some(doc) => Load::StoreFailed(SyncError::Io {
                        path: self.dir.join("updates").join(doc.as_str()),
                        source: std::io::Error::other(
                            "another program keeps the hub's log open, so the project cannot be \
                             read whole",
                        ),
                    }),
                    None => Load::TimedOut,
                };
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Event::Shutdown) | Err(RecvTimeoutError::Disconnected) => return Load::Shutdown,
                _ => {}
            }
        }
    }

    fn serve(self, mut relay: Relay, mut store: Option<PeerHandle>, mut notes: StoreNotes) {
        let mut peers: BTreeMap<PeerHandle, PeerInfo> = BTreeMap::new();
        let mut retry_store_at: Option<Instant> = None;
        let mut idle_since = Some(Instant::now());
        let (mut received, mut sent) = (0u64, 0u64);
        let mut tick = self.ticks.empty;
        loop {
            let mut shutdown = false;
            let first = match self.rx.recv_timeout(tick) {
                Ok(ev) => Some(ev),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    shutdown = true;
                    None
                }
            };
            let mut connected = false;
            for ev in first
                .into_iter()
                .chain(std::iter::from_fn(|| self.rx.try_recv().ok()))
            {
                match ev {
                    Event::Wake => {}
                    Event::Connect {
                        transport,
                        info,
                        reply,
                    } => {
                        let config = client_config(&relay, self.client_backlog);
                        let handle = relay.connect_with(transport, config);
                        tracing::info!(
                            project = %self.id,
                            peer = ?handle,
                            addr = %info.addr,
                            token = %info.token,
                            access = info.access.as_str(),
                            "client connected"
                        );
                        peers.insert(handle, info);
                        let _ = reply.send(handle);
                        connected = true;
                    }
                    Event::Shutdown => shutdown = true,
                }
            }
            self.waker.pending.store(false, Ordering::Release);
            let out = relay.pump();
            received += out.received as u64;
            sent += out.sent as u64;
            // Before the disconnects below forget who a failed peer was.
            self.log_skipped(out.errors, &peers);
            for (handle, e) in out.disconnected {
                if Some(handle) == store {
                    self.store_failed(&e, &mut store, &mut retry_store_at);
                } else if let Some(info) = peers.remove(&handle) {
                    tracing::info!(project = %self.id, peer = ?handle, addr = %info.addr, reason = %e, "client disconnected");
                }
            }
            notes.check(&self.id, &relay, store);
            // Nobody is editing, so holding writes back gains nothing, and the
            // next pump may be a whole empty tick away: write what the store's
            // interval held back (e.g. the last steps of a drag right before the
            // client quit) now. Cheap when there is nothing to write.
            if peers.is_empty() && store.is_some() {
                let out = relay.flush();
                sent += out.sent as u64;
                self.log_skipped(out.errors, &peers);
                if let Some((_, e)) = out
                    .disconnected
                    .into_iter()
                    .find(|(h, _)| Some(*h) == store)
                {
                    self.store_failed(&e, &mut store, &mut retry_store_at);
                }
            }
            // The old store was only dropped because its link failed, so nothing
            // could be flushed to it. Its directory claims only what it holds
            // (`DirTransport` writes nothing after a failed write), and the new
            // session sends everything it lacks as soon as it said hello (its
            // first send is never held back). Not when unloading: a link
            // opened now would be closed before its first scan answered, and
            // nothing would reach it.
            if !shutdown && store.is_none() && retry_store_at.is_some_and(|t| Instant::now() >= t) {
                match open_store(&self.dir, self.dir_config(), &self.waker) {
                    Ok(t) => {
                        let config = store_config(&relay, self.store_send_interval);
                        store = Some(relay.connect_with(Box::new(t), config));
                        retry_store_at = None;
                        tracing::info!(project = %self.id, "project directory reattached");
                    }
                    Err(e) => {
                        tracing::warn!(project = %self.id, error = %e, "cannot reopen project directory");
                        retry_store_at = Some(Instant::now() + self.store_retry() * 6);
                    }
                }
            }
            if peers.is_empty() {
                idle_since.get_or_insert_with(Instant::now);
            } else {
                idle_since = None;
            }
            // Poll fast right after traffic, then back off.
            tick = if peers.is_empty() {
                self.ticks.empty
            } else if out.received > 0 || connected {
                self.ticks.active
            } else {
                (tick * 2).clamp(self.ticks.active, self.ticks.quiet)
            };
            self.publish_status(&relay, &peers, store, &notes, idle_since, received, sent);
            if shutdown {
                break;
            }
        }
        // Clients still connected (a shutdown; an idle unload has none): tell
        // each that the hub is going away, and go on reading, importing and
        // writing what it sent until it answers (spec 3.1). A client that sent
        // its last edits and closed at the same moment would otherwise take
        // the hub's closing frame for the answer to its own and report the
        // edits as delivered, while nothing read them.
        let closing: Vec<PeerHandle> = (peers.keys().copied())
            .filter(|h| relay.start_closing(*h))
            .collect();
        let deadline = Instant::now() + CLIENTS_CLOSE_WAIT;
        while peers.keys().any(|h| closing.contains(h)) && Instant::now() < deadline {
            let out = relay.pump();
            self.log_skipped(out.errors, &peers);
            for (handle, e) in out.disconnected {
                if Some(handle) == store {
                    self.store_failed(&e, &mut store, &mut retry_store_at);
                } else if let Some(info) = peers.remove(&handle) {
                    tracing::info!(project = %self.id, peer = ?handle, addr = %info.addr, reason = %e, "client disconnected");
                }
            }
            std::thread::sleep(self.ticks.active);
        }
        let silent = peers.keys().filter(|h| closing.contains(h)).count();
        if silent > 0 {
            tracing::info!(project = %self.id, clients = silent, "clients did not answer the hub going away in time");
        }
        // Unload and shutdown both end here. A final pump, then force out what
        // the store's interval held back (with clients still connected, the
        // last edits would otherwise never reach the disk), then wait until
        // the store's thread wrote it: its `send` only queues, so this is the
        // only place a failed last write shows, and what the store did not
        // save is known only after it (the store's notes read before the
        // close may lack what its last writes found, or list a log they
        // rewrote). Dropping the relay closes every connection.
        let out = relay.pump();
        let flushed = relay.flush();
        self.log_skipped(out.errors.into_iter().chain(flushed.errors), &peers);
        for (handle, e) in out.disconnected.into_iter().chain(flushed.disconnected) {
            if Some(handle) == store {
                tracing::error!(project = %self.id, error = %e, "project directory failed while closing; the last edits may not be saved");
                store = None;
            }
        }
        if let Some(handle) = store
            && let Some((closed, after)) = relay.close_peer_with_notes(handle)
        {
            notes.closed(&self.id, handle, &after);
            self.report_closed(&relay, closed, &after);
        }
        drop(relay);
        tracing::info!(project = %self.id, "project closed");
    }

    /// Log what the relay skipped for a peer (`RelayOutcome::errors`; the
    /// link goes on). A document that does not fit in one message to a
    /// client is logged when it is skipped, and again only when a retry does
    /// not fit either (spec 2.4 step 3), with what helps
    /// ([`too_large_hint`]); so is another client's presence that does not
    /// fit for it. A snapshot a client asked for (BAE clients do not; the
    /// protocol allows it) that does not fit gets the same warning, though
    /// the layer's updates still reach it and the snapshot is tried again
    /// only after it reconnects.
    fn log_skipped(
        &self,
        errors: impl IntoIterator<Item = (PeerHandle, SyncError)>,
        peers: &BTreeMap<PeerHandle, PeerInfo>,
    ) {
        for (handle, e) in errors {
            let info = peers.get(&handle);
            match &e {
                SyncError::MessageTooLarge {
                    doc: Some(doc),
                    size,
                    max,
                } => {
                    tracing::warn!(
                        project = %self.id,
                        peer = ?handle,
                        addr = ?info.map(|i| i.addr),
                        error = %e,
                        "a document does not fit in one message to this client; it is not \
                         sent to it until the client has more of it from elsewhere or \
                         reconnects ({})",
                        too_large_hint(
                            doc,
                            *size,
                            *max,
                            self.max_message,
                            info.and_then(|i| i.max_incoming)
                        )
                    );
                }
                SyncError::MessageTooLarge { doc: None, .. } => {
                    tracing::warn!(
                        project = %self.id,
                        peer = ?handle,
                        addr = ?info.map(|i| i.addr),
                        error = %e,
                        "a collaborator's presence (a very long selection) does not fit in \
                         one message to this client; it is not shown to it until a smaller \
                         one fits"
                    );
                }
                _ => {
                    tracing::warn!(project = %self.id, peer = ?handle, error = %e, "skipped a message");
                }
            }
        }
    }

    /// The project directory's link closed with `closed`, after its last
    /// writes, and its notes `after` as they were then
    /// (`Relay::close_peer_with_notes`). `Ok`: every edit it took is saved
    /// (no log lacks edits, and nothing of a document whose log is of a
    /// newer format was taken: no client sent any of it, and the load
    /// warned about it), so nothing is logged. Otherwise one error, which
    /// lists the documents whose edits are not saved and why, if there are
    /// any: a log that lacks edits, and a document whose log is of a newer
    /// format only if the relay holds some of it. The directory cannot read
    /// that log, so usually that means a client sent edits of it; in a
    /// project directory copied in from a shared folder, other clients'
    /// logs or the saved sublayers may hold the document too, and then it
    /// is named although nothing of it may have been taken (the link does
    /// not say which documents it took edits of).
    ///
    /// The close returns the first error it met. A write of the last edits
    /// that failed (a full or unwritable disk) comes first, and leaves its
    /// document's log lacking edits, so listed: the error then begins with
    /// "project directory failed", as the error of a link that failed while
    /// running does, which the admin's guide maps to the disk. Only when the
    /// close's error is its own report of edits it did not write
    /// ([`SyncError::is_not_written`]: no read or write failed) does it say
    /// "closed the project directory": the disk is not the cause then.
    /// Without documents to list (a failed write that leaves none listed),
    /// the error says the last edits may not be saved, beginning with
    /// "project directory failed" as well.
    fn report_closed(&self, relay: &Relay, closed: Result<(), SyncError>, after: &LinkNotes) {
        let Err(e) = closed else {
            return;
        };
        let docs: Vec<String> = after
            .not_written
            .iter()
            .filter(|(doc, why)| {
                !matches!(why, NotWritten::NewerFormat { .. })
                    || relay.docs().version(doc).is_some_and(|v| !v.is_empty())
            })
            .map(|(doc, why)| describe(doc, why))
            .collect();
        if docs.is_empty() {
            tracing::error!(project = %self.id, error = %e, "project directory failed while closing; the last edits may not be saved");
        } else if e.is_not_written() {
            tracing::error!(
                project = %self.id,
                error = %e,
                docs = ?docs,
                "closed the project directory; edits to these documents are not saved in it"
            );
        } else {
            tracing::error!(
                project = %self.id,
                error = %e,
                docs = ?docs,
                "project directory failed while closing; edits to these documents are not saved \
                 in it"
            );
        }
    }

    /// The project directory's link failed: stop using it, reopen it later.
    fn store_failed(
        &self,
        e: &SyncError,
        store: &mut Option<PeerHandle>,
        retry_at: &mut Option<Instant>,
    ) {
        tracing::error!(project = %self.id, error = %e, "project directory failed; edits are not being saved");
        *store = None;
        *retry_at = Some(Instant::now() + self.store_retry());
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_status(
        &self,
        relay: &Relay,
        peers: &BTreeMap<PeerHandle, PeerInfo>,
        store: Option<PeerHandle>,
        notes: &StoreNotes,
        idle_since: Option<Instant>,
        received: u64,
        sent: u64,
    ) {
        let clients: BTreeMap<PeerHandle, Option<ClientId>> = relay.peers().into_iter().collect();
        let status = ProjectStatus {
            peers: peers
                .iter()
                .map(|(h, info)| PeerStatus {
                    client: clients
                        .get(h)
                        .cloned()
                        .flatten()
                        .map(|c| c.as_str().to_owned()),
                    token: info.token.to_string(),
                    access: info.access,
                    addr: info.addr.to_string(),
                    connected_ms: info
                        .connected
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as u64),
                    max_incoming: info.max_incoming.map(|n| n as u64),
                })
                .collect(),
            docs: relay.docs().doc_keys().len(),
            store_ok: store.is_some(),
            not_saved: notes.not_saved.iter().map(|(d, _)| d.to_string()).collect(),
            not_compacted: notes.not_compacted.iter().map(|d| d.to_string()).collect(),
            idle_since,
            messages_received: received,
            messages_sent: sent,
        };
        *self.status.lock().expect("status lock") = status;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn project_ids() {
        assert!(ProjectId::new("film-a_01").is_ok());
        for bad in ["", "a b", "../x", "a/b", "a.b", "é", &"x".repeat(65)] {
            assert!(ProjectId::new(bad).is_err(), "{bad:?}");
        }
    }

    /// The hub opts in to the cleanup of departed clients (spec 4.7), which
    /// `DirConfig` leaves off by default.
    #[test]
    fn the_project_directory_is_cleaned_up() {
        let config = store_dir_config();
        assert_eq!(
            config.inactive_after,
            Some(DirConfig::RECOMMENDED_INACTIVE_AFTER)
        );
        assert_eq!(DirConfig::default().inactive_after, None);
        assert!(!config.watch);
    }

    /// A log record: `len: u32 LE`, the first 8 bytes of its BLAKE3, payload
    /// (spec 4.2).
    fn record(payload: &[u8]) -> Vec<u8> {
        let mut out = (payload.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&blake3::hash(payload).as_bytes()[..8]);
        out.extend_from_slice(payload);
        out
    }

    /// Log output of a `tracing` subscriber, for tests.
    #[derive(Clone, Default)]
    struct CapturedLog(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CapturedLog {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl CapturedLog {
        /// Warnings and errors, written here.
        fn subscriber(&self) -> impl tracing::Subscriber + Send + Sync + 'static {
            self.subscriber_at(tracing::Level::WARN)
        }

        /// What is logged at `level` and above, written here.
        fn subscriber_at(
            &self,
            level: tracing::Level,
        ) -> impl tracing::Subscriber + Send + Sync + 'static {
            let log = self.clone();
            tracing_subscriber::fmt()
                .with_writer(move || log.clone())
                .with_ansi(false)
                .with_max_level(level)
                .finish()
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    /// The hub's own log of a document is of a newer format (a newer bae-hub
    /// ran on this data directory, then this one): the load warns about it
    /// (project and document) before the project is ready, the project
    /// opens, the log is left as it is, and the status (`/v1/projects`)
    /// lists the document as not saved. Edits to it are taken and not
    /// written.
    #[test]
    fn a_newer_format_own_log_is_reported_at_load() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        let doc_dir = dir.join("updates").join("anim").join("a");
        fs::create_dir_all(&doc_dir).unwrap();
        let header = format!(
            r#"{{"format":"{}","version":{},"doc":"anim/a","client":"{HUB_CLIENT}","generation":"x"}}"#,
            bae_sync::LOG_FORMAT,
            bae_sync::LOG_VERSION + 1
        );
        let log = doc_dir.join(format!("{HUB_CLIENT}.log"));
        let bytes = [record(header.as_bytes()), b"newer records".to_vec()].concat();
        fs::write(&log, &bytes).unwrap();
        let config = HubConfig::new(tmp.path());

        // The start of the relay thread, as `Project::open` runs it before
        // the project is ready (on this thread, to capture its log).
        let id = ProjectId::new("film").unwrap();
        let (thread, _events, _status) = RelayThread::new(id.clone(), dir.clone(), &config);
        let warnings = CapturedLog::default();
        let started = tracing::subscriber::with_default(warnings.subscriber(), || thread.start());
        let started = started.unwrap().expect("loaded");
        assert_eq!(
            started.notes.not_saved,
            [(
                DocKey::parse("anim/a").unwrap(),
                NotWritten::NewerFormat {
                    version: u64::from(bae_sync::LOG_VERSION) + 1
                }
            )]
        );
        let text = warnings.text();
        assert!(
            text.contains("WARN")
                && text.contains("project=film")
                && text.contains("anim/a")
                && text.contains("newer format version"),
            "{text}"
        );
        // With the store's error about it (its log as the first scan found
        // it).
        assert!(text.contains("written by a newer version of BAE"), "{text}");
        // Let go of the directory.
        drop(started);
        drop(thread);

        // Nobody edits it: nothing is lost, so the unload logs no error
        // (the load warned).
        let (project, captured) = open_captured(dir.clone(), &config, None);
        let deadline = Instant::now() + Duration::from_secs(20);
        while project.status().not_saved.is_empty() {
            assert!(Instant::now() < deadline, "not reported");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(project.status().not_saved, ["anim/a"]);
        assert!(project.status().store_ok);
        project.shutdown();
        let text = captured.text();
        assert!(text.contains("newer format version"), "{text}");
        assert!(!text.contains("ERROR"), "{text}");
        assert_eq!(fs::read(&log).unwrap(), bytes, "left as it is");

        // A client holds it: its edits reach the store, which does not
        // write them, and the unload says so in one error.
        let (project, captured) = open_captured(dir, &config, None);
        let max = HubLimits::default().max_incoming;
        let mut clients = vec![TestClient::join(&project, "editor", &base(), max)];
        pump_until(&mut clients, "hello", |c| {
            c[0].session.remote_versions().is_some()
        });
        project.shutdown();
        let text = captured.text();
        let errors: Vec<&str> = text.lines().filter(|l| l.contains("ERROR")).collect();
        assert!(
            errors.len() == 1
                && errors[0].contains("edits to these documents are not saved")
                && errors[0].contains("anim/a (its log is of a newer format version"),
            "{text}"
        );
        assert_eq!(fs::read(&log).unwrap(), bytes, "left as it is");
    }

    /// The warning about a document that does not fit in one message to a
    /// client says what helps. It used to tell the admin to raise
    /// `max_message_mib` in every case: at the default (256 MiB) the hub then
    /// refuses to start, and when the client's own limit is the smaller one
    /// the hub's setting changes nothing. At the default it then said the
    /// layer could sync once "made smaller", but deleting content from it
    /// only adds to the ops the client lacks. Later it looked only at the
    /// limits, not at the message: a 300 MiB layer got "raise
    /// max_message_mib" on a 64 MiB hub, and with both limits at 64 MiB only
    /// the client's was blamed.
    #[test]
    fn the_too_large_warning_says_what_helps() {
        let check = |hub_max_mib: u64| {
            let mut c = HubConfig::new(".");
            c.apply_file(
                crate::config::FileConfig::parse(&format!(
                    "[limits]\nmax_message_mib = {hub_max_mib}"
                ))
                .unwrap(),
            );
            c.validate().is_ok()
        };
        let layer = DocKey::parse("anim/a").unwrap();
        let most = HubLimits::default().max_incoming;
        let default = HubConfig::new(".").limits.max_message;
        assert_eq!(default, most);
        assert!(!check((most >> 20) as u64 + 1));
        assert!(check((most >> 20) as u64));
        const MIB: usize = 1 << 20;

        // Over what the hub can send at all: nothing helps but new layers,
        // whatever the limits and whatever the client takes.
        for (hub_max, client) in [
            (default, Some(default)),
            (default, Some(512 * MIB)),
            (default, None),
            (64 * MIB, Some(64 * MIB)),
            (64 * MIB, Some(256 * MIB)),
        ] {
            let max = client.map_or(hub_max, |c| c.min(hub_max));
            let hint = too_large_hint(&layer, 300 * MIB, max, hub_max, client);
            assert!(
                !hint.contains("raising")
                    && !hint.contains("own setting")
                    && hint.contains("256 MiB is the most the hub sends")
                    && hint.contains("deleting content")
                    && hint.contains("history")
                    && hint.contains("new, smaller layers"),
                "{hub_max} {client:?}: {hint}"
            );
        }
        // The version history is no layer: no advice about layers.
        let hint = too_large_hint(&DocKey::History, 300 * MIB, default, default, None);
        assert!(
            hint.contains("version history") && !hint.contains("layer"),
            "{hint}"
        );

        // Only the hub's limit is below it: raise it, by enough (an older
        // client did not say what it takes, and takes what the hub sends).
        for client in [Some(most), Some(150 * MIB), None] {
            let hint = too_large_hint(&layer, 100 * MIB + 1, 64 * MIB, 64 * MIB, client);
            assert!(
                hint.contains("max_message_mib in [limits] is 64 MiB")
                    && hint.contains("raising it to 101 or more"),
                "{client:?}: {hint}"
            );
        }
        // Only the client's: the hub's setting does not help.
        for hub_max in [default, 200 * MIB] {
            let hint = too_large_hint(&layer, 100 * MIB, 64 * MIB, hub_max, Some(64 * MIB));
            assert!(
                hint.contains("takes at most 64 MiB per message") && hint.contains("does not help"),
                "{hub_max}: {hint}"
            );
        }
        // Both, also when they are equal.
        for (hub_max, client) in [(64 * MIB, 64 * MIB), (64 * MIB, 32 * MIB)] {
            let hint = too_large_hint(&layer, 100 * MIB, client, hub_max, Some(client));
            assert!(
                hint.contains("max_message_mib in [limits] is 64 MiB")
                    && hint.contains("only raising both, to 100 MiB or more"),
                "{hub_max} {client}: {hint}"
            );
        }
    }

    /// Sizes in the warning are in the largest unit they have a whole one
    /// of. A client may say it takes a few bytes (`x-bae-max-incoming`
    /// takes any positive number): in MiB that read "0.00 MiB".
    #[test]
    fn small_limits_in_the_too_large_warning_are_not_zero() {
        let hub_max = HubLimits::default().max_incoming;
        let layer = DocKey::parse("anim/a").unwrap();
        for (max, want) in [
            (100, "100 bytes"),
            (1023, "1023 bytes"),
            (1024, "1 KiB"),
            (5242, "5.12 KiB"),
            (300 << 10, "300 KiB"),
            (3 << 19, "1.50 MiB"),
            (64 << 20, "64 MiB"),
        ] {
            let hint = too_large_hint(&layer, max + 1, max, hub_max, Some(max));
            assert!(
                hint.contains(&format!("takes at most {want} per message")),
                "{max}: {hint}"
            );
            assert!(!hint.contains("0.00"), "{max}: {hint}");
        }
    }

    /// Client sessions hold back at the configured `max_backlog_mib`, not at
    /// the session default (which happens to equal the hub's default).
    #[test]
    fn client_sessions_use_the_configured_backlog() {
        let relay = Relay::new(hub_client());
        let config = client_config(&relay, 3 << 20);
        assert_eq!(config.max_backlog, Some(3 << 20));
        assert_eq!(config.client, relay.peer_config().client);
    }

    /// A link that takes messages up to `.1` bytes, as a hub link does.
    struct Limited(bae_sync::MemoryTransport, usize);

    impl Transport for Limited {
        fn send(&mut self, msg: bae_sync::Message) -> Result<(), SyncError> {
            let size = msg.encoded_len();
            if size > self.1 {
                return Err(SyncError::MessageTooLarge {
                    doc: msg.doc().cloned(),
                    size,
                    max: self.1,
                });
            }
            self.0.send(msg)
        }

        fn recv(&mut self) -> Result<Option<bae_sync::Message>, SyncError> {
            self.0.recv()
        }

        fn max_message_size(&self) -> Option<usize> {
            Some(self.1)
        }
    }

    /// A client of a project's relay thread, linked to it in memory.
    struct TestClient {
        docs: bae_sync::MemDocs,
        session: bae_sync::SyncSession,
        link: Limited,
        /// Documents of the `MessageTooLarge` errors it reported.
        too_large: Vec<DocKey>,
    }

    impl TestClient {
        /// Joins with `root` and `anim/a` as in `base`; both ends of the
        /// link take at most `max` bytes per message.
        fn join(project: &Project, name: &str, base: &[u8], max: usize) -> TestClient {
            Self::join_with(project, name, base, max, |link| Box::new(link))
        }

        /// Like [`join`](Self::join), with the hub's end of the link made by
        /// `hub_end` from the plain one.
        fn join_with(
            project: &Project,
            name: &str,
            base: &[u8],
            max: usize,
            hub_end: impl FnOnce(Limited) -> Box<dyn Transport + Send>,
        ) -> TestClient {
            let (ours, theirs) = bae_sync::MemoryTransport::pair();
            let info = PeerInfo {
                token: Arc::from(name),
                access: Access::Write,
                addr: SocketAddr::from(([127, 0, 0, 1], 1)),
                connected: SystemTime::now(),
                max_incoming: Some(max),
            };
            project
                .connect(hub_end(Limited(theirs, max)), info)
                .unwrap();
            let mut docs = bae_sync::MemDocs::new();
            for doc in ["root", "anim/a"] {
                docs.load(DocKey::parse(doc).unwrap(), base).unwrap();
            }
            TestClient {
                docs,
                session: bae_sync::SyncSession::new(SessionConfig::new(
                    ClientId::new(name).unwrap(),
                )),
                link: Limited(ours, max),
                too_large: Vec::new(),
            }
        }

        fn pump(&mut self) {
            let out = self.session.pump(&mut self.docs, &mut self.link).unwrap();
            for e in out.errors {
                match e {
                    SyncError::MessageTooLarge { doc: Some(doc), .. } => self.too_large.push(doc),
                    e => panic!("{e}"),
                }
            }
        }

        /// `len` pseudo-random letters under `name` in `doc`.
        fn note(&self, doc: &str, name: &str, len: usize, seed: u64) {
            let mut x = seed | 1;
            let text: String = (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    char::from(b'a' + (x % 26) as u8)
                })
                .collect();
            let d = self.docs.get(&DocKey::parse(doc).unwrap()).unwrap();
            d.get_map("m").insert(name, text).unwrap();
            d.commit();
        }

        /// Whether it has everything `from` has of `doc`.
        fn has_all_of(&self, from: &TestClient, doc: &str) -> bool {
            let doc = DocKey::parse(doc).unwrap();
            let want = from.docs.version(&doc).unwrap();
            self.docs
                .version(&doc)
                .is_some_and(|v| v.includes_vv(&want))
        }
    }

    /// The hub's end of a client link. Once `hold` is set, what the client
    /// sends stays unread (it reaches the hub after the hub's last ordinary
    /// read) until the hub starts closing (`Transport::start_closing`);
    /// then it is delivered, followed by the client's answer (`Closed`),
    /// unless the client is `silent` (a dead link). Nothing is sent to the
    /// client once closing.
    struct LateEdits {
        link: Limited,
        hold: Arc<AtomicBool>,
        silent: bool,
        closing: bool,
    }

    impl Transport for LateEdits {
        fn send(&mut self, msg: bae_sync::Message) -> Result<(), SyncError> {
            if self.closing {
                return Ok(());
            }
            self.link.send(msg)
        }

        fn recv(&mut self) -> Result<Option<bae_sync::Message>, SyncError> {
            if self.hold.load(Ordering::Acquire) && !self.closing {
                return Ok(None);
            }
            match self.link.recv()? {
                Some(m) => Ok(Some(m)),
                None if self.closing && !self.silent => Err(SyncError::Closed),
                None => Ok(None),
            }
        }

        fn max_message_size(&self) -> Option<usize> {
            self.link.max_message_size()
        }

        fn start_closing(&mut self) -> bool {
            self.closing = true;
            true
        }
    }

    /// A hub shutting down with clients connected tells each it is going
    /// away (`Relay::start_closing`) and reads what it sent until it
    /// answers, then writes it: an edit that reaches the hub only after its
    /// last ordinary read is in the project directory. The hub used to pump
    /// once more and drop the connection with that edit unread, and a
    /// client closing at the same moment saw its close succeed (spec 3.1).
    /// A client that never answers holds the shutdown up for at most
    /// `CLIENTS_CLOSE_WAIT`, and what it delivered is written all the same.
    #[test]
    fn a_shutdown_reads_what_clients_sent_until_they_answer() {
        for silent in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("film");
            fs::create_dir_all(&dir).unwrap();
            let config = HubConfig::new(tmp.path());
            let (project, _log) = open_captured(dir.clone(), &config, None);
            let base = base();
            let max = HubLimits::default().max_incoming;
            let hold = Arc::new(AtomicBool::new(false));
            let held = hold.clone();
            let mut clients = vec![TestClient::join_with(
                &project,
                "late",
                &base,
                max,
                move |link| {
                    Box::new(LateEdits {
                        link,
                        hold: held,
                        silent,
                        closing: false,
                    })
                },
            )];
            let log = dir.join("updates").join("root").join("hub.log");
            pump_until(&mut clients, "the base saved", |_| log.exists());
            hold.store(true, Ordering::Release);
            clients[0].note("root", "last", 100, 1);
            clients[0].pump();
            assert!(!saved_all_of(&dir, &clients[0], "root"), "not read yet");
            project.shutdown();
            assert!(saved_all_of(&dir, &clients[0], "root"), "silent: {silent}");
        }
    }

    fn pump_until(clients: &mut [TestClient], what: &str, done: impl Fn(&[TestClient]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            for c in clients.iter_mut() {
                c.pump();
            }
            if done(clients) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A small document for clients to start `root` and `anim/a` with.
    fn base() -> Vec<u8> {
        let base = bae_model::loro::LoroDoc::new();
        base.get_map("m").insert("base", "base").unwrap();
        base.commit();
        base.export(bae_model::loro::ExportMode::Snapshot).unwrap()
    }

    /// Project `film` in `dir`, its relay thread started as `Project::open`
    /// starts it (with `store` as the project directory's settings, if
    /// given) and logging its warnings and errors to the returned log.
    fn open_captured(
        dir: PathBuf,
        config: &HubConfig,
        store: Option<DirConfig>,
    ) -> (Project, CapturedLog) {
        let log = CapturedLog::default();
        let id = ProjectId::new("film").unwrap();
        let (mut thread, events, status) = RelayThread::new(id.clone(), dir, config);
        thread.test_store_config = store;
        let subscriber = log.subscriber();
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            tracing::subscriber::with_default(subscriber, || thread.run(ready_tx));
        });
        ready_rx.recv().unwrap().unwrap();
        let project = Project {
            id,
            events,
            status,
            thread: Mutex::new(Some(handle)),
        };
        (project, log)
    }

    /// The largest record in the hub's logs of `docs` in project directory
    /// `dir`.
    fn largest_record(dir: &Path, docs: &[&str]) -> usize {
        let mut largest = 0;
        for doc in docs {
            let bytes = fs::read(dir.join("updates").join(doc).join("hub.log")).unwrap();
            let mut at = 0;
            while let Some(head) = bytes.get(at..at + 12) {
                let len = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
                largest = largest.max(len);
                at += 12 + len;
            }
        }
        largest
    }

    /// Whether the hub's log of `doc` in project directory `dir` holds
    /// everything `from` has of it: the versions of its records, together,
    /// include `from`'s. A record being written right now (cut short, or
    /// not matching its checksum yet) and what follows it do not count.
    fn saved_all_of(dir: &Path, from: &TestClient, doc: &str) -> bool {
        let want = from.docs.version(&DocKey::parse(doc).unwrap()).unwrap();
        let Ok(bytes) = fs::read(dir.join("updates").join(doc).join("hub.log")) else {
            return false;
        };
        let mut saved = bae_model::loro::VersionVector::default();
        let mut at = 0;
        while let Some(head) = bytes.get(at..at + 12) {
            let len = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
            let Some(payload) = bytes.get(at + 12..at + 12 + len) else {
                break;
            };
            if blake3::hash(payload).as_bytes()[..8] != head[4..] {
                break;
            }
            // The first record is the header, which is no message.
            if let Ok(
                bae_sync::Message::Updates { version, .. }
                | bae_sync::Message::Snapshot { version, .. },
            ) = bae_sync::Message::decode(payload)
            {
                saved.merge(&version);
            }
            at += 12 + len;
        }
        saved.includes_vv(&want)
    }

    /// What a [`ScriptedNotes`] link's close finds (as a store's last
    /// writes do): the notes then, and the error it returns, if any.
    type ScriptedClose = Option<(LinkNotes, Option<SyncError>)>;

    /// A store link whose notes the test sets.
    #[derive(Clone, Default)]
    struct ScriptedNotes {
        notes: Arc<Mutex<(u64, LinkNotes)>>,
        closing: Arc<Mutex<ScriptedClose>>,
    }

    impl ScriptedNotes {
        /// Change the notes (`notes_seq` moves).
        fn set(&self, change: impl FnOnce(&mut LinkNotes)) {
            let mut notes = self.notes.lock().unwrap();
            change(&mut notes.1);
            notes.0 += 1;
        }

        /// Closing makes the notes `notes` and fails with `error`, if any.
        fn on_close(&self, notes: LinkNotes, error: Option<SyncError>) {
            *self.closing.lock().unwrap() = Some((notes, error));
        }
    }

    impl Transport for ScriptedNotes {
        fn send(&mut self, _: bae_sync::Message) -> Result<(), SyncError> {
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<bae_sync::Message>, SyncError> {
            Ok(None)
        }

        fn notes(&self) -> LinkNotes {
            self.notes.lock().unwrap().1.clone()
        }

        fn notes_seq(&self) -> u64 {
            self.notes.lock().unwrap().0
        }

        fn close(&mut self) -> Result<(), SyncError> {
            let Some((notes, error)) = self.closing.lock().unwrap().take() else {
                return Ok(());
            };
            self.set(|n| *n = notes);
            error.map_or(Ok(()), Err)
        }
    }

    /// The hub's log of a document cannot be read for as long as the project
    /// may take to load: nobody gets the project without what is in it. One
    /// that only takes its time is served meanwhile, as before.
    #[test]
    fn a_project_with_a_log_it_cannot_read_is_not_served() {
        let tmp = tempfile::tempdir().unwrap();
        let config = HubConfig::new(tmp.path());
        let id = ProjectId::new("film").unwrap();
        let (thread, _events, _) = RelayThread::new(id, tmp.path().join("film"), &config);
        let mut relay = Relay::new(hub_client());
        let notes = ScriptedNotes::default();
        let link = store_config(&relay, Duration::ZERO);
        let store = relay.connect_with(Box::new(notes.clone()), link);
        let wait = Duration::from_millis(50);
        assert!(matches!(
            thread.load(&mut relay, store, wait),
            Load::TimedOut
        ));
        notes.set(|n| n.unread = vec![DocKey::parse("root").unwrap()]);
        let Load::StoreFailed(e) = thread.load(&mut relay, store, wait) else {
            panic!("served without the log");
        };
        assert!(e.to_string().contains("keeps the hub's log open"), "{e}");
        assert!(e.to_string().contains("root"), "{e}");
    }

    /// A store's close error for edits it did not write
    /// ([`SyncError::not_written`]).
    fn not_written(why: &str) -> SyncError {
        SyncError::not_written(PathBuf::from("hub.log"), why)
    }

    /// A store's close error for a write that failed.
    fn disk_error(why: &str) -> SyncError {
        SyncError::Io {
            path: PathBuf::from("hub.log"),
            source: std::io::Error::other(why.to_owned()),
        }
    }

    /// The hub warns once about each document the store newly lists, per
    /// reason, also when the store's notes change again for other reasons
    /// (another document, a new `last_error`, another size of a snapshot
    /// too large); a log that was being
    /// rewritten gets an info line once it was, and is warned about again
    /// if it comes back. A document that moves from `Rewriting` to
    /// `TooLarge` gets the warning about that, and no info line; one that
    /// leaves `TooLarge` (a snapshot that fits after all) gets the info
    /// line. A document of a newer format that leaves the list does not
    /// (one link never does that: its log was not rewritten).
    #[test]
    fn the_store_notes_are_reported_once_per_document_and_reason() {
        let project = ProjectId::new("film").unwrap();
        let mut relay = Relay::new(hub_client());
        let store = ScriptedNotes::default();
        let handle = relay.connect(Box::new(store.clone()));
        let mut notes = StoreNotes::default();
        let log = CapturedLog::default();
        let mut check = |change: &dyn Fn(&mut LinkNotes)| -> String {
            store.set(change);
            let before = log.text().len();
            tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
                notes.check(&project, &relay, Some(handle));
            });
            log.text()[before..].to_owned()
        };
        let [root, a, b, c] =
            ["root", "anim/a", "anim/b", "anim/c"].map(|d| DocKey::parse(d).unwrap());
        let rewriting = "is being rewritten from a snapshot";
        let too_large = "the snapshot to rewrite it with is larger than a log record";
        let rewritten = "was rewritten: their edits are saved again";
        let not_compacted = "their logs are saved but not compacted";
        let newer = "of a newer format version";
        let only = |text: &str, level: &str, what: &str, doc: &DocKey| {
            assert_eq!(text.lines().count(), 1, "{text}");
            assert!(
                text.contains(level) && text.contains(what) && text.contains(&format!("[\"{doc}")),
                "{text}"
            );
        };

        let text = check(&|n| {
            n.last_error = Some("e1".into());
            n.not_written = vec![(root.clone(), NotWritten::Rewriting)];
        });
        only(&text, "WARN", rewriting, &root);
        let text = check(&|n| {
            n.not_written = vec![
                (a.clone(), NotWritten::TooLarge { size: 3 << 30 }),
                (root.clone(), NotWritten::Rewriting),
            ];
        });
        only(&text, "WARN", too_large, &a);
        // The store's notes change for other reasons: nothing new.
        let text = check(&|n| n.last_error = Some("e2".into()));
        assert_eq!(text, "");
        // Another snapshot too large (a re-request's answer): same reason.
        let text = check(&|n| n.not_written[0].1 = NotWritten::TooLarge { size: 4 << 30 });
        assert_eq!(text, "");
        let text = check(&|n| {
            n.not_written = vec![(a.clone(), NotWritten::TooLarge { size: 3 << 30 })];
        });
        only(&text, "INFO", rewritten, &root);
        let text = check(&|n| {
            n.not_written = vec![
                (a.clone(), NotWritten::TooLarge { size: 3 << 30 }),
                (root.clone(), NotWritten::Rewriting),
            ];
        });
        only(&text, "WARN", rewriting, &root);
        let text = check(&|n| {
            n.not_written = vec![
                (a.clone(), NotWritten::TooLarge { size: 3 << 30 }),
                (root.clone(), NotWritten::TooLarge { size: 2 << 30 }),
            ];
        });
        only(&text, "WARN", too_large, &root);
        let text = check(&|n| n.not_compacted = vec![b.clone()]);
        only(&text, "WARN", not_compacted, &b);
        let text = check(&|n| n.last_error = Some("e3".into()));
        assert_eq!(text, "");
        let text = check(&|n| {
            n.not_written
                .push((c.clone(), NotWritten::NewerFormat { version: 2 }));
        });
        only(&text, "WARN", newer, &c);
        let text = check(&|n| n.last_error = Some("e4".into()));
        assert_eq!(text, "");
        let text = check(&|n| {
            n.not_written = vec![(root.clone(), NotWritten::TooLarge { size: 2 << 30 })];
        });
        only(&text, "INFO", rewritten, &a);
        assert!(!text.contains(c.as_str()), "{text}");
        assert_eq!(
            notes.not_saved,
            [(root, NotWritten::TooLarge { size: 2 << 30 })]
        );
        assert_eq!(notes.not_compacted, [b]);
    }

    /// The project directory's link failed while a log was being
    /// rewritten and another was not compacted, and the hub reopened it:
    /// the new link starts with empty notes, which do not mean the log was
    /// rewritten (no info line), and what the new link lists is its own
    /// report (warned about again), also when its first notes list it
    /// already (a layer not compacted is found so again on every reopen).
    #[test]
    fn a_reopened_store_link_reports_its_own_notes() {
        let project = ProjectId::new("film").unwrap();
        let mut relay = Relay::new(hub_client());
        let mut notes = StoreNotes::default();
        let log = CapturedLog::default();
        let [root, a] = ["root", "anim/a"].map(|d| DocKey::parse(d).unwrap());
        let check = |notes: &mut StoreNotes, relay: &Relay, store: Option<PeerHandle>| {
            let before = log.text().len();
            tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
                notes.check(&project, relay, store);
            });
            log.text()[before..].to_owned()
        };
        let rewriting = |text: &str| text.contains("WARN") && text.contains("is being rewritten");
        let not_compacted = |text: &str| text.contains("WARN") && text.contains("not compacted");
        let old = ScriptedNotes::default();
        old.set(|n| {
            n.not_written = vec![(root.clone(), NotWritten::Rewriting)];
            n.not_compacted = vec![a.clone()];
        });
        let handle = relay.connect(Box::new(old));
        let text = check(&mut notes, &relay, Some(handle));
        assert!(rewriting(&text) && not_compacted(&text), "{text}");
        // The link fails (`store_failed`): no store until it is reopened.
        relay.disconnect(handle);
        assert_eq!(check(&mut notes, &relay, None), "");
        let new = ScriptedNotes::default();
        let handle = relay.connect(Box::new(new.clone()));
        let text = check(&mut notes, &relay, Some(handle));
        assert_eq!(text, "", "nothing was rewritten yet");
        new.set(|n| n.not_written = vec![(root.clone(), NotWritten::Rewriting)]);
        let text = check(&mut notes, &relay, Some(handle));
        assert!(text.lines().count() == 1 && rewriting(&text), "{text}");
        new.set(|n| n.not_written.clear());
        let text = check(&mut notes, &relay, Some(handle));
        assert!(
            text.contains("INFO") && text.contains("was rewritten"),
            "{text}"
        );
        new.set(|n| n.not_compacted = vec![a.clone()]);
        let text = check(&mut notes, &relay, Some(handle));
        assert!(text.lines().count() == 1 && not_compacted(&text), "{text}");
        // That link fails too; the next one's first notes list both again.
        relay.disconnect(handle);
        assert_eq!(check(&mut notes, &relay, None), "");
        let again = ScriptedNotes::default();
        again.set(|n| {
            n.not_written = vec![(root.clone(), NotWritten::Rewriting)];
            n.not_compacted = vec![a.clone()];
        });
        let handle = relay.connect(Box::new(again));
        let text = check(&mut notes, &relay, Some(handle));
        assert!(
            text.lines().count() == 2 && rewriting(&text) && not_compacted(&text),
            "{text}"
        );
    }

    /// At unload the hub reports from the store's notes after its close
    /// (its last writes happen in the close): a log being rewritten that
    /// the close rewrote gets the info line and no error; one whose
    /// snapshot the close found too large is named in the one error, with
    /// no info line. A document whose log is of a newer format is named
    /// only if the relay holds edits of it (a client sent them): nothing
    /// of one nobody sent is lost.
    #[test]
    fn the_unload_reports_the_store_notes_after_its_close() {
        let [root, b, c] = ["root", "anim/b", "anim/c"].map(|d| DocKey::parse(d).unwrap());
        let newer = NotWritten::NewerFormat { version: 2 };
        for rewritten in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let config = HubConfig::new(tmp.path());
            let id = ProjectId::new("film").unwrap();
            let (thread, events, _) = RelayThread::new(id, tmp.path().join("film"), &config);
            // The relay holds edits of `anim/c` (a client sent them), none
            // of `anim/b`.
            let mut docs = bae_sync::MemDocs::new();
            let loro = bae_model::loro::LoroDoc::new();
            loro.get_map("m").insert("a", 1).unwrap();
            loro.commit();
            docs.load(
                c.clone(),
                &loro.export(bae_model::loro::ExportMode::Snapshot).unwrap(),
            )
            .unwrap();
            let mut relay = Relay::with_docs(hub_client(), docs);
            let store = ScriptedNotes::default();
            let before = vec![
                (b.clone(), newer),
                (c.clone(), newer),
                (root.clone(), NotWritten::Rewriting),
            ];
            store.set(|n| n.not_written = before.clone());
            if rewritten {
                let mut after = before.clone();
                after.retain(|(doc, _)| *doc != root);
                store.on_close(
                    LinkNotes {
                        not_written: after,
                        ..LinkNotes::default()
                    },
                    None,
                );
            } else {
                let mut after = before.clone();
                after[2].1 = NotWritten::TooLarge { size: 2 << 30 };
                store.on_close(
                    LinkNotes {
                        not_written: after,
                        ..LinkNotes::default()
                    },
                    Some(not_written("too large")),
                );
            }
            let handle = relay.connect(Box::new(store));
            events.send(Event::Shutdown).unwrap();
            let log = CapturedLog::default();
            tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
                thread.serve(relay, Some(handle), StoreNotes::default());
            });
            let text = log.text();
            let lines = |level: &str, what: &str| -> Vec<&str> {
                text.lines()
                    .filter(|l| l.contains(level) && l.contains(what))
                    .collect()
            };
            assert_eq!(lines("WARN", "is being rewritten").len(), 1, "{text}");
            let info = lines("INFO", "was rewritten");
            let errors = lines("ERROR", "");
            if rewritten {
                assert!(info.len() == 1 && info[0].contains("[\"root\"]"), "{text}");
                assert!(errors.is_empty(), "{text}");
            } else {
                assert!(info.is_empty(), "{text}");
                assert!(
                    errors.len() == 1
                        && errors[0].contains("edits to these documents are not saved")
                        && errors[0].contains("root (the snapshot to rewrite its log with")
                        && errors[0].contains("anim/c (its log is of a newer format")
                        && !errors[0].contains("anim/b")
                        && !errors[0].contains("project directory failed"),
                    "{text}"
                );
            }
        }
    }

    /// The project directory's link fails in the round that unloads the
    /// project, its reopening already due: it is not reopened then (a link
    /// opened now would be closed before its first scan answered, and
    /// nothing would reach it). The failure is reported, nothing else.
    #[test]
    fn the_store_is_not_reopened_in_the_round_that_unloads() {
        /// A store link whose reads fail.
        struct Failing;

        impl Transport for Failing {
            fn send(&mut self, _: bae_sync::Message) -> Result<(), SyncError> {
                Ok(())
            }

            fn recv(&mut self) -> Result<Option<bae_sync::Message>, SyncError> {
                Err(disk_error("unreadable"))
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        fs::create_dir_all(&dir).unwrap();
        let config = HubConfig::new(tmp.path());
        let id = ProjectId::new("film").unwrap();
        let (mut thread, events, _) = RelayThread::new(id, dir, &config);
        thread.test_store_retry = Some(Duration::ZERO);
        let mut relay = Relay::new(hub_client());
        let handle = relay.connect(Box::new(Failing));
        events.send(Event::Shutdown).unwrap();
        let log = CapturedLog::default();
        tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
            thread.serve(relay, Some(handle), StoreNotes::default());
        });
        let text = log.text();
        assert!(
            text.contains("project directory failed; edits are not being saved")
                && !text.contains("reattached")
                && !text.contains("cannot reopen"),
            "{text}"
        );
    }

    /// A write of the last edits that failed at unload (a full or unwritable
    /// disk) leaves its document's log lacking edits, so the document is
    /// listed; the error begins with "project directory failed" as while
    /// running (which the admin's guide maps to the disk). Only the close's
    /// own report of edits it did not write begins with "closed the project
    /// directory".
    #[test]
    fn a_last_write_that_failed_is_reported_as_the_directory_failing() {
        let root = DocKey::parse("root").unwrap();
        for disk in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let config = HubConfig::new(tmp.path());
            let id = ProjectId::new("film").unwrap();
            let (thread, events, _) = RelayThread::new(id, tmp.path().join("film"), &config);
            let mut relay = Relay::new(hub_client());
            let store = ScriptedNotes::default();
            let error = if disk {
                disk_error("No space left on device")
            } else {
                not_written("the log lacks edits")
            };
            store.on_close(
                LinkNotes {
                    not_written: vec![(root.clone(), NotWritten::Rewriting)],
                    ..LinkNotes::default()
                },
                Some(error),
            );
            let handle = relay.connect(Box::new(store));
            events.send(Event::Shutdown).unwrap();
            let log = CapturedLog::default();
            tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
                thread.serve(relay, Some(handle), StoreNotes::default());
            });
            let text = log.text();
            let errors: Vec<&str> = text.lines().filter(|l| l.contains("ERROR")).collect();
            assert!(
                errors.len() == 1 && errors[0].contains("root (its log lacks edits"),
                "{text}"
            );
            let failed = "project directory failed while closing; edits to these documents are \
                          not saved in it";
            if disk {
                assert!(
                    errors[0].contains(failed) && errors[0].contains("No space left"),
                    "{text}"
                );
            } else {
                assert!(
                    errors[0].contains("closed the project directory")
                        && !errors[0].contains("project directory failed"),
                    "{text}"
                );
            }
        }
    }

    /// A close that fails with no document to name (a failed write the
    /// notes do not show; or only a document whose log is of a newer
    /// format, of which the relay holds nothing) is still one error at
    /// unload, saying the last edits may not be saved, with the close's
    /// error.
    #[test]
    fn a_failed_close_that_names_no_document_is_reported() {
        let b = DocKey::parse("anim/b").unwrap();
        let newer = vec![(b, NotWritten::NewerFormat { version: 2 })];
        for not_written in [Vec::new(), newer] {
            let tmp = tempfile::tempdir().unwrap();
            let config = HubConfig::new(tmp.path());
            let id = ProjectId::new("film").unwrap();
            let (thread, events, _) = RelayThread::new(id, tmp.path().join("film"), &config);
            let mut relay = Relay::new(hub_client());
            let store = ScriptedNotes::default();
            store.set(|n| n.not_written = not_written.clone());
            store.on_close(
                LinkNotes {
                    not_written: not_written.clone(),
                    ..LinkNotes::default()
                },
                Some(disk_error("disk full")),
            );
            let handle = relay.connect(Box::new(store));
            events.send(Event::Shutdown).unwrap();
            let log = CapturedLog::default();
            tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
                thread.serve(relay, Some(handle), StoreNotes::default());
            });
            let text = log.text();
            let errors: Vec<&str> = text.lines().filter(|l| l.contains("ERROR")).collect();
            assert!(
                errors.len() == 1
                    && errors[0].contains("the last edits may not be saved")
                    && errors[0].contains("disk full")
                    && !errors[0].contains("anim/b"),
                "{text}"
            );
        }
    }

    /// Each warning about documents the store does not save carries the
    /// store's `last_error` only if it is about one of them (it names the
    /// hub's log of one): the link's last problem may be about another
    /// document (here the rewriting log was deleted underneath the store,
    /// which sets no error, after the other document's snapshot was too
    /// large), or about none.
    #[test]
    fn a_warning_carries_the_stores_error_only_if_it_is_about_its_documents() {
        let project = ProjectId::new("film").unwrap();
        let mut relay = Relay::new(hub_client());
        let store = ScriptedNotes::default();
        let handle = relay.connect(Box::new(store.clone()));
        let [root, a] = ["root", "anim/a"].map(|d| DocKey::parse(d).unwrap());
        let a_log = Path::new("/data/projects/film")
            .join("updates")
            .join(a.as_str())
            .join(format!("{HUB_CLIENT}.log"));
        let about_a = format!("{}: the snapshot is too large", a_log.display());
        let mut notes = StoreNotes::default();
        let log = CapturedLog::default();
        let mut check = |change: &dyn Fn(&mut LinkNotes)| -> String {
            store.set(change);
            let before = log.text().len();
            tracing::subscriber::with_default(log.subscriber_at(tracing::Level::INFO), || {
                notes.check(&project, &relay, Some(handle));
            });
            log.text()[before..].to_owned()
        };
        let text = check(&|n| {
            n.last_error = Some(about_a.clone());
            n.not_written = vec![
                (a.clone(), NotWritten::TooLarge { size: 3 << 30 }),
                (root.clone(), NotWritten::Rewriting),
            ];
            n.not_compacted = vec![root.clone()];
        });
        let line = |what: &str| -> &str {
            text.lines()
                .find(|l| l.contains(what))
                .unwrap_or_else(|| panic!("{what}: {text}"))
        };
        assert!(line("is being rewritten").contains("[\"root\"]"), "{text}");
        assert!(!line("is being rewritten").contains("too large"), "{text}");
        assert!(!line("not compacted").contains("too large"), "{text}");
        // As the log shows a field (quoted, `\` doubled on Windows).
        assert!(
            line("the snapshot to rewrite it with").contains(&format!("{about_a:?}")),
            "{text}"
        );
        let text = check(&|n| {
            n.last_error = Some("transport closed".into());
            n.not_written.push((
                DocKey::parse("anim/c").unwrap(),
                NotWritten::NewerFormat { version: 2 },
            ));
        });
        assert!(
            text.lines().count() == 1 && !text.contains("transport closed"),
            "{text}"
        );
    }

    /// A store error names the hub's log of a document as the first scan
    /// found it walking the directory (`\` between all its components on
    /// Windows: the warning at load about a newer log) or as
    /// `DirTransport::log_path` builds it (a nested sublayer's ID keeps its
    /// `/` there). Either is about that document, whichever the platform:
    /// on Windows the first used to be taken for none of the warning's
    /// documents, so the warning about a nested sublayer's newer log
    /// carried no error.
    #[test]
    fn a_store_error_names_a_log_with_either_separator() {
        let [root, a] = ["root", "anim/a"].map(|d| DocKey::parse(d).unwrap());
        let notes = |error: String| LinkNotes {
            last_error: Some(error),
            ..LinkNotes::default()
        };
        for path in [
            format!(r"C:\data\projects\film\updates\anim\a\{HUB_CLIENT}.log"),
            format!(r"C:\data\projects\film\updates\anim/a\{HUB_CLIENT}.log"),
            format!("/data/projects/film/updates/anim/a/{HUB_CLIENT}.log"),
        ] {
            let n = notes(format!("{path}: written by a newer version of BAE"));
            assert_eq!(error_about(&n, &[&a]), n.last_error.as_deref().unwrap());
            assert_eq!(error_about(&n, &[&root]), "", "{path}");
        }
        // A layer whose ID starts the same is another one.
        let n = notes(format!(r"C:\data\updates\anim\ab\{HUB_CLIENT}.log: x"));
        assert_eq!(error_about(&n, &[&a]), "");
    }

    /// Which side logs a layer that does not fit in one message (what
    /// deploy/README.md and the README tell admins). The hub warns when it
    /// holds a layer it cannot send to a client: grown in edits that each
    /// fit, a newcomer lacks all of them. A client whose own edit does not
    /// fit skips it and reports it itself: nothing reaches the hub, which
    /// logs nothing.
    #[test]
    fn the_hub_warns_only_about_layers_it_cannot_send() {
        const LIMIT: usize = 64 << 10;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        fs::create_dir_all(&dir).unwrap();
        let mut config = HubConfig::new(tmp.path());
        config.limits.max_message = LIMIT;
        config.limits.max_incoming = LIMIT;
        // The relay thread, as `Project::open` starts it, logging here.
        let log = CapturedLog::default();
        let id = ProjectId::new("film").unwrap();
        let (thread, events, status) = RelayThread::new(id.clone(), dir, &config);
        let subscriber = log.subscriber();
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            tracing::subscriber::with_default(subscriber, || thread.run(ready_tx));
        });
        ready_rx.recv().unwrap().unwrap();
        let project = Project {
            id,
            events,
            status,
            thread: Mutex::new(Some(handle)),
        };
        let base = bae_model::loro::LoroDoc::new();
        base.get_map("m").insert("base", "base").unwrap();
        base.commit();
        let base = base.export(bae_model::loro::ExportMode::Snapshot).unwrap();
        let mut clients = vec![
            TestClient::join(&project, "editor", &base, LIMIT),
            TestClient::join(&project, "early", &base, LIMIT),
        ];
        pump_until(&mut clients, "hello", |c| {
            c.iter().all(|c| c.session.remote_versions().is_some())
        });

        // The editor's own edit does not fit: it skips it and says so.
        clients[0].note("root", "big", 100 << 10, 1);
        pump_until(&mut clients, "the editor's report", |c| {
            !c[0].too_large.is_empty()
        });
        clients[0].note("anim/a", "small", 100, 2);
        pump_until(&mut clients, "the small edit", |c| {
            c[1].has_all_of(&c[0], "anim/a")
        });
        assert_eq!(clients[0].too_large, [DocKey::parse("root").unwrap()]);
        assert!(!clients[1].has_all_of(&clients[0], "root"));
        assert_eq!(log.text(), "", "the hub logged a layer it never got");

        // `anim/a` grows in edits that each fit; a newcomer lacks them all.
        for i in 0..4 {
            clients[0].note("anim/a", &format!("note{i}"), 20 << 10, 3 + i);
            pump_until(&mut clients, "a note", |c| c[1].has_all_of(&c[0], "anim/a"));
        }
        clients.push(TestClient::join(&project, "late", &base, LIMIT));
        let deadline = Instant::now() + Duration::from_secs(20);
        while !log.text().contains("does not fit") {
            assert!(Instant::now() < deadline, "no warning");
            for c in &mut clients {
                c.pump();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        project.shutdown();
        let text = log.text();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(
            text.contains("WARN")
                && text.contains("does not fit in one message to this client")
                && text.contains("for document anim/a"),
            "{text}"
        );
        // The hint knows what this client said it takes (`PeerInfo`): as
        // little as the hub sends, so raising the hub's alone does not help.
        assert!(text.contains("only raising both"), "{text}");
        assert!(!clients[2].has_all_of(&clients[0], "anim/a"));
        assert!(clients.iter().all(|c| c.too_large.len() <= 1));
    }

    /// An update larger than a log record of the project directory
    /// (lowered to 64 KiB here; 1 GiB for real, where a client sends at most
    /// 256 MiB, so such an update is several edits written together, or the
    /// catch-up after the store link reopened): the hub relays the edit to
    /// the other client, and its store does not write it, nor ask for a
    /// snapshot to rewrite the log with (it would hold that update, so it
    /// is larger than a record too). The hub warns once why the document is
    /// not saved (and never that its log is being rewritten: it used to ask
    /// for that snapshot first), also after the store's notes changed again
    /// (the other document's log deleted and rewritten), lists the document
    /// in `not_saved` (`/v1/projects`), keeps its store link (a failure
    /// would reopen it every 5 seconds, reading the whole project directory
    /// and exporting that layer again each time), goes on saving the other
    /// documents, and at unload logs one error that says which documents
    /// are not saved and why.
    #[test]
    fn a_change_over_the_store_record_limit_is_reported_not_saved() {
        const LIMIT: usize = 64 << 10;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        fs::create_dir_all(&dir).unwrap();
        let config = HubConfig::new(tmp.path());
        let store = DirConfig {
            record_limit: LIMIT,
            ..store_dir_config()
        };
        let (project, log) = open_captured(dir.clone(), &config, Some(store));
        let base = base();
        let max = HubLimits::default().max_incoming;
        let mut clients = vec![
            TestClient::join(&project, "editor", &base, max),
            TestClient::join(&project, "viewer", &base, max),
        ];
        // The base is saved first: reaching the store in one update with
        // the big edit, it would not be written either.
        let saved = |doc: &str| dir.join("updates").join(doc).join("hub.log");
        pump_until(&mut clients, "the base saved", |_| {
            saved("root").exists() && saved("anim/a").exists()
        });

        let warning = "the snapshot to rewrite it with is larger than a log record";
        clients[0].note("anim/a", "big", LIMIT + (16 << 10), 1);
        // The status is published right after the warning is logged.
        pump_until(&mut clients, "relayed and reported", |c| {
            c[1].has_all_of(&c[0], "anim/a")
                && log.text().contains(warning)
                && project.status().not_saved == ["anim/a"]
        });
        assert!(project.status().not_compacted.is_empty());
        // The other document's log is deleted underneath the store and
        // rewritten: the store's notes change twice more.
        fs::remove_file(saved("root")).unwrap();
        clients[0].note("root", "small", 100, 2);
        pump_until(&mut clients, "the other document rewritten", |c| {
            c[1].has_all_of(&c[0], "root") && saved("root").exists()
        });
        // The log is in place a moment before the store's notes say so, and
        // the relay looks at them on its next round: wait for the status,
        // not for a fixed time.
        pump_until(
            &mut clients,
            "only the big edit's document not saved",
            |_| {
                let status = project.status();
                status.store_ok && status.not_saved == ["anim/a"]
            },
        );
        let text = log.text();
        assert!(!text.contains("project directory failed"), "{text}");
        assert_eq!(text.matches(warning).count(), 1, "{text}");
        assert!(
            !text
                .lines()
                .any(|l| l.contains("is being rewritten") && l.contains("[\"anim/a\"]")),
            "{text}"
        );
        assert!(
            text.lines()
                .any(|l| l.contains("WARN") && l.contains(warning) && l.contains("anim/a")),
            "{text}"
        );
        assert!(clients.iter().all(|c| c.too_large.is_empty()));

        let before = log.text().len();
        project.shutdown();
        let text = log.text()[before..].to_owned();
        let errors: Vec<&str> = text.lines().filter(|l| l.contains("ERROR")).collect();
        assert!(
            errors.len() == 1
                && errors[0].contains("edits to these documents are not saved")
                && errors[0].contains("anim/a (the snapshot to rewrite its log with is")
                && !errors[0].contains("root ("),
            "{text}"
        );
        // Only what fits was written: the other document's edits are there
        // after a reload, the oversized one is not.
        assert!(largest_record(&dir, &["root", "anim/a"]) <= LIMIT);
        let reloaded = Project::open(ProjectId::new("film").unwrap(), dir, &config).unwrap();
        let mut late = vec![TestClient::join(&reloaded, "late", &base, max)];
        pump_until(&mut late, "the saved document", |c| {
            c[0].has_all_of(&clients[0], "root")
        });
        assert!(!late[0].has_all_of(&clients[0], "anim/a"));
        reloaded.shutdown();
    }

    /// A layer that grows in edits that each fit in a log record of the
    /// project directory (lowered to 64 KiB here), while its snapshot does
    /// not: its log is not compacted. The hub warns once, lists it in
    /// `not_compacted` (`/v1/projects`), not in `not_saved`, saves every
    /// edit (all there after a reload), and logs no error at unload.
    ///
    /// Each edit is saved before the next is made, or edits reach the store
    /// as one update: the relay sends what it took in since its last round
    /// together (its thread running late), and sends again, together, what
    /// it sent before a late answer of the store to its `Hello` came (the
    /// store's thread running late: the answer is from before it wrote those
    /// edits, and the relay takes a folder's answer as the whole truth).
    /// From five edits on that update is over the limit, and the log is
    /// rewritten from a snapshot instead, which does not fit either. The
    /// test used to leave 50 ms between edits, and both happened on a busy
    /// machine.
    #[test]
    fn a_layer_whose_snapshot_is_over_the_store_record_limit_is_saved_uncompacted() {
        const LIMIT: usize = 64 << 10;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        fs::create_dir_all(&dir).unwrap();
        let mut config = HubConfig::new(tmp.path());
        // Each edit is written as it comes, so each is a record of its own.
        config.store_send_interval = Duration::ZERO;
        // A snapshot is asked for after every write.
        let store = DirConfig {
            record_limit: LIMIT,
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..store_dir_config()
        };
        let (project, log) = open_captured(dir.clone(), &config, Some(store));
        let base = base();
        let max = HubLimits::default().max_incoming;
        let mut clients = vec![TestClient::join(&project, "editor", &base, max)];
        pump_until(&mut clients, "hello", |c| {
            c[0].session.remote_versions().is_some()
        });
        // Pumps until `done`; says what the store reported if it times out.
        let wait =
            |clients: &mut [TestClient], what: &str, done: &dyn Fn(&[TestClient]) -> bool| {
                let deadline = Instant::now() + Duration::from_secs(20);
                loop {
                    for c in clients.iter_mut() {
                        c.pump();
                    }
                    if done(clients) {
                        return;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "{what}: not saved {:?}; {}",
                        project.status().not_saved,
                        log.text()
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
        for i in 0..6 {
            clients[0].note("anim/a", &format!("note{i}"), 15 << 10, 3 + i);
            wait(&mut clients, "an edit saved", &|c| {
                saved_all_of(&dir, &c[0], "anim/a")
            });
        }
        wait(&mut clients, "not compacted reported", &|_| {
            !project.status().not_compacted.is_empty()
        });
        clients[0].note("anim/a", "last", 100, 10);
        wait(&mut clients, "the last edit saved", &|c| {
            saved_all_of(&dir, &c[0], "anim/a")
        });
        let status = project.status();
        assert_eq!(status.not_compacted, ["anim/a"]);
        assert!(status.not_saved.is_empty());
        assert!(status.store_ok);
        project.shutdown();
        let text = log.text();
        assert_eq!(
            text.matches("their logs are saved but not compacted")
                .count(),
            1,
            "{text}"
        );
        assert!(
            text.lines()
                .all(|l| !l.contains("ERROR")
                    && (!l.contains("WARN") || l.contains("not compacted"))),
            "{text}"
        );
        assert!(largest_record(&dir, &["root", "anim/a"]) <= LIMIT);
        let reloaded = Project::open(ProjectId::new("film").unwrap(), dir, &config).unwrap();
        let mut late = vec![TestClient::join(&reloaded, "late", &base, max)];
        pump_until(&mut late, "every edit saved", |c| {
            c[0].has_all_of(&clients[0], "anim/a")
        });
        reloaded.shutdown();
    }

    /// An edit the store held back until the unload's flush, and that its
    /// last writes then do not save (an update over its record limit,
    /// lowered to 64 KiB here): the store's notes before its close do not
    /// list the document (no warning names it, not even one racing the
    /// store's thread at unload), the ones after do, and the unload's error
    /// names it and why. It does not name another document whose log is of
    /// a newer format but that no client holds: nothing of it was sent, so
    /// nothing of it is lost (the load warned about it).
    #[test]
    fn what_the_last_writes_do_not_save_is_reported_at_unload() {
        const LIMIT: usize = 64 << 10;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        let newer = dir.join("updates").join("anim").join("b");
        fs::create_dir_all(&newer).unwrap();
        let header = format!(
            r#"{{"format":"{}","version":{},"doc":"anim/b","client":"{HUB_CLIENT}","generation":"x"}}"#,
            bae_sync::LOG_FORMAT,
            bae_sync::LOG_VERSION + 1
        );
        fs::write(
            newer.join(format!("{HUB_CLIENT}.log")),
            [record(header.as_bytes()), b"newer records".to_vec()].concat(),
        )
        .unwrap();
        let mut config = HubConfig::new(tmp.path());
        // The store's first write goes out at once, later ones only with
        // the unload's flush.
        config.store_send_interval = Duration::from_secs(600);
        let store = DirConfig {
            record_limit: LIMIT,
            ..store_dir_config()
        };
        let (project, log) = open_captured(dir.clone(), &config, Some(store));
        let base = base();
        let max = HubLimits::default().max_incoming;
        let mut clients = vec![
            TestClient::join(&project, "editor", &base, max),
            TestClient::join(&project, "viewer", &base, max),
        ];
        let saved = |doc: &str| dir.join("updates").join(doc).join("hub.log");
        pump_until(&mut clients, "the first write", |_| {
            saved("root").exists() || saved("anim/a").exists()
        });
        clients[0].note("anim/a", "big", LIMIT + (16 << 10), 1);
        pump_until(&mut clients, "relayed", |c| {
            c[1].has_all_of(&c[0], "anim/a")
        });
        assert_eq!(project.status().not_saved, ["anim/b"], "held back");
        project.shutdown();
        let text = log.text();
        assert!(
            !text
                .lines()
                .any(|l| l.contains("WARN") && l.contains("anim/a")),
            "{text}"
        );
        let errors: Vec<&str> = text.lines().filter(|l| l.contains("ERROR")).collect();
        assert!(
            errors.len() == 1
                && errors[0].contains("closed the project directory")
                && errors[0].contains("edits to these documents are not saved")
                && errors[0].contains("anim/a (the snapshot to rewrite its log with is at least")
                && !errors[0].contains("root (")
                && !errors[0].contains("anim/b"),
            "{text}"
        );
        assert!(largest_record(&dir, &["root"]) <= LIMIT);
    }

    /// Two clients made documents whose names differ only in case
    /// (`agent/Claude`, `agent/claude`; spec 4.1): where file names ignore
    /// case they would be one log file of the hub. The first keeps it; the
    /// second is relayed but not saved, with a warning that says why, and
    /// the store link does not fail. Nothing is set aside as damaged.
    #[test]
    fn a_document_named_like_another_but_for_case_is_relayed_not_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        fs::create_dir_all(&dir).unwrap();
        let config = HubConfig::new(tmp.path());
        let (project, log) = open_captured(dir.clone(), &config, Some(store_dir_config()));
        let base = base();
        let max = HubLimits::default().max_incoming;
        let mut clients = vec![
            TestClient::join(&project, "alice", &base, max),
            TestClient::join(&project, "bob", &base, max),
        ];
        let (upper, lower) = ("agent/Claude", "agent/claude");
        let saved = |doc: &str| dir.join("updates").join(doc).join("hub.log");
        clients[0]
            .docs
            .load(DocKey::parse(upper).unwrap(), &base)
            .unwrap();
        clients[0].note(upper, "a", 100, 1);
        pump_until(&mut clients, "the first saved", |_| saved(upper).exists());
        let first = fs::read(saved(upper)).unwrap();
        clients[1]
            .docs
            .load(DocKey::parse(lower).unwrap(), &base)
            .unwrap();
        clients[1].note(lower, "b", 100, 2);
        pump_until(&mut clients, "the second reported", |_| {
            project.status().not_saved == [lower]
        });
        // More edits to both: the first is saved, the second is not.
        clients[0].note(upper, "a2", 100, 3);
        clients[1].note(lower, "b2", 100, 4);
        pump_until(&mut clients, "the first saved again", |_| {
            fs::read(saved(upper)).unwrap().len() > first.len()
        });
        // The log's header names its document (JSON at the start).
        let of_upper = |path: &Path| {
            String::from_utf8_lossy(&fs::read(path).unwrap())
                .contains(&format!("\"doc\":\"{upper}\""))
        };
        assert!(of_upper(&saved(upper)));
        // Where file names ignore case this is the same file; elsewhere
        // nothing was written for it.
        assert!(!saved(lower).exists() || of_upper(&saved(lower)));
        let names = walkdir(&dir.join("updates"));
        assert!(!names.iter().any(|n| n.contains("corrupt")), "{names:?}");
        let text = log.text();
        assert!(!text.contains("project directory failed"), "{text}");
        assert!(
            text.lines().any(|l| l.contains("WARN")
                && l.contains(lower)
                && l.contains("differs only in case")),
            "{text}"
        );
        assert!(project.status().store_ok);
    }

    /// Every file under `dir`, as paths relative to it.
    fn walkdir(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_owned()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.push(p.strip_prefix(dir).unwrap().display().to_string());
                }
            }
        }
        out
    }

    /// The store's last write fails at unload (as on a full or unwritable
    /// disk; here the hub's log of the document was replaced with a
    /// directory): the error names the document, and begins with "project
    /// directory failed" (the disk), not "closed the project directory".
    #[test]
    fn a_last_write_that_fails_at_unload_names_the_document_and_the_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("film");
        fs::create_dir_all(&dir).unwrap();
        let mut config = HubConfig::new(tmp.path());
        // The store's first write goes out at once, later ones only with
        // the unload's flush.
        config.store_send_interval = Duration::from_secs(600);
        let (project, log) = open_captured(dir.clone(), &config, None);
        let base = base();
        let max = HubLimits::default().max_incoming;
        let mut clients = vec![
            TestClient::join(&project, "editor", &base, max),
            TestClient::join(&project, "viewer", &base, max),
        ];
        let saved = dir.join("updates").join("anim").join("a").join("hub.log");
        pump_until(&mut clients, "the first write", |_| saved.exists());
        fs::remove_file(&saved).unwrap();
        fs::create_dir(&saved).unwrap();
        clients[0].note("anim/a", "late", 100, 1);
        pump_until(&mut clients, "relayed", |c| {
            c[1].has_all_of(&c[0], "anim/a")
        });
        project.shutdown();
        let text = log.text();
        let errors: Vec<&str> = text.lines().filter(|l| l.contains("ERROR")).collect();
        assert!(
            errors.len() == 1
                && errors[0].contains(
                    "project directory failed while closing; edits to these documents are not \
                     saved in it"
                )
                && errors[0].contains("not a regular file")
                && errors[0].contains("anim/a (its log lacks edits and was not rewritten yet)"),
            "{text}"
        );
    }
}

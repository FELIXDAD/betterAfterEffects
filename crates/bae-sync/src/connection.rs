//! [`Connection`]: share or join a project from the thread that owns the
//! stage, without ever blocking it (`docs/spec/sync.md` §7).
//!
//! Everything that waits for the disk or the network happens on background
//! threads: opening the shared folder (a scan of every log on the NAS),
//! the hub's TCP connect and WebSocket handshake, dropping a dead link, and
//! closing (which waits until the hub confirmed it read our last messages).
//! The stage thread calls [`Connection::pump`] every frame or tick: it adopts a
//! link once a worker has one ready, then pumps the [`SyncSession`].
//!
//! When a link fails (an error, or a hub that went silent) the connection
//! goes offline, keeps the local edits (the documents are never touched by a
//! disconnect) and retries with exponential backoff; a fresh link plus
//! [`SyncSession::reset`] makes both sides exchange `Hello`s and send each
//! other what is missing. Failures that retrying does not fix (bad token, no
//! access, no such project, client ID in use) wait for [`Connection::retry`],
//! or a slow retry.

use std::collections::BTreeSet;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bae_model::loro::LoroDoc;
use bae_model::{PrimPath, StageEvent};

use crate::client::ClientId;
use crate::dir::{DirConfig, DirTransport};
use crate::docs::DocSet;
use crate::error::SyncError;
#[cfg(feature = "hub")]
use crate::hub::{HubLimits, HubTransport};
use crate::presence::{PeerPresence, PresenceState};
use crate::protocol::{DocKey, Message};
use crate::session::{SessionConfig, SyncSession};
use crate::threaded::ThreadedTransport;
use crate::transport::{Access, LinkNotes, Transport};

/// `min_send_interval` of shared-folder sessions (spec 4.5): a drag becomes a
/// few appends per second on the NAS instead of dozens.
pub const FOLDER_SEND_INTERVAL: Duration = Duration::from_millis(300);
/// How often the I/O thread of a shared-folder link looks for news (the folder
/// itself is scanned every [`DirConfig::poll_interval`]).
const FOLDER_TICK: Duration = Duration::from_millis(10);
/// A folder's lock held by our own client ID may be one that is just being
/// let go (another process of ours that is quitting; links of this process
/// are waited for, see [`Releasing`]): [`Failure::ClientIdInUse`] only once it
/// lasted this long.
const CLIENT_ID_GRACE: Duration = Duration::from_secs(2);
/// Connect attempts in a row that may fail on our own lock file in a shared
/// folder we can write ([`DirTransport::open`] denied, the write probe not)
/// before the next one joins it read-only after all. A lock file that is
/// being deleted (spec 7.5) is gone by then (each attempt already waits
/// [`crate::dir::LOCK_WAIT`] for it); one that stays unopenable (a read-only
/// copy, another user's file) would keep the connection offline for good.
const LOCK_DENIED_ATTEMPTS: u32 = 3;
/// How often the closing thread looks whether the link took what waits
/// ([`send_paced`]).
const CLOSE_POLL: Duration = Duration::from_millis(2);
/// How often the I/O thread of a hub link reads the socket.
#[cfg(feature = "hub")]
const HUB_TICK: Duration = Duration::from_millis(2);
/// Hubs: what a connect attempt may take beyond its own timeouts (starting
/// its thread, looking up the name) before it counts as unresponsive.
#[cfg(feature = "hub")]
const HUB_CONNECT_SLACK: Duration = Duration::from_secs(1);

/// Where the project is shared.
#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    /// A shared folder: the `.bae` project directory, usually on a NAS share
    /// (spec §4).
    Folder(PathBuf),
    /// A hub (feature `hub`, spec §3.1): `ws://host:port/projects/<id>` and the
    /// team token, sent as `Authorization: Bearer <token>`.
    #[cfg(feature = "hub")]
    Hub { url: String, token: Option<String> },
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Folder(path) => f.debug_tuple("Folder").field(path).finish(),
            #[cfg(feature = "hub")]
            Target::Hub { url, token } => f
                .debug_struct("Hub")
                // Never print the secret, also not the `?token=` form.
                .field("url", &redact_token(url))
                .field("token", &token.as_ref().map(|_| "…"))
                .finish(),
        }
    }
}

/// `url` with the value of a `token` query parameter (the hub's alternative to
/// the header) replaced by `…`.
#[cfg(feature = "hub")]
fn redact_token(url: &str) -> std::borrow::Cow<'_, str> {
    let Some((base, rest)) = url.split_once('?') else {
        return url.into();
    };
    let (query, fragment) = match rest.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (rest, None),
    };
    let is_token = |pair: &str| {
        let key = pair.split_once('=').map_or(pair, |(k, _)| k);
        key.eq_ignore_ascii_case("token")
    };
    if !query.split('&').any(is_token) {
        return url.into();
    }
    let query: Vec<&str> = query
        .split('&')
        .map(|pair| if is_token(pair) { "token=…" } else { pair })
        .collect();
    let mut out = format!("{base}?{}", query.join("&"));
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out.into()
}

impl Target {
    /// Recommended session settings for this target: shared folders send at
    /// most every [`FOLDER_SEND_INTERVAL`] and do not repeat `Hello`s (the
    /// folder never loses data, spec 4.5); hubs send at once and say `Hello`
    /// every 5 seconds (the hub drops connections silent for 60 seconds).
    pub fn session_config(&self, client: ClientId) -> SessionConfig {
        let mut config = SessionConfig::new(client);
        match self {
            Target::Folder(_) => {
                config.hello_interval = None;
                config.min_send_interval = FOLDER_SEND_INTERVAL;
            }
            #[cfg(feature = "hub")]
            Target::Hub { .. } => {}
        }
        config
    }

    /// Whether the target can be used at all (a hub URL's scheme and host),
    /// without touching the disk or the network.
    fn check(&self) -> Result<(), SyncError> {
        match self {
            Target::Folder(_) => Ok(()),
            #[cfg(feature = "hub")]
            Target::Hub { url, token } => crate::hub::check_url(url, token.as_deref()),
        }
    }
}

/// When to retry after a link failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Backoff {
    /// Wait before the first retry; doubles after every failed attempt...
    pub first: Duration,
    /// ...up to this.
    pub max: Duration,
    /// Up to this fraction (0 to 1) of each wait is taken off at random, so
    /// clients that lost the same hub do not all come back at the same moment.
    pub jitter: f64,
    /// A link that stayed up this long counts as stable: after it drops, the
    /// retries start again from `first`.
    pub stable_after: Duration,
    /// Retry failures that need attention ([`Failure`]: bad token, no access,
    /// client ID in use) this often anyway, e.g. in case the other session
    /// with our client ID quit. `None`: only on [`Connection::retry`]. Also
    /// how often a shared-folder link that is read-only checks whether the
    /// folder can be written now (and if so connects again, writable).
    pub failed_retry: Option<Duration>,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            first: Duration::from_millis(500),
            max: Duration::from_secs(30),
            jitter: 0.25,
            stable_after: Duration::from_secs(10),
            failed_retry: Some(Duration::from_secs(60)),
        }
    }
}

impl Backoff {
    /// Wait after `failures` failed attempts in a row (0: the first retry),
    /// before jitter.
    pub fn delay(&self, failures: u32) -> Duration {
        let factor = 1u32 << failures.min(24);
        self.first.saturating_mul(factor).min(self.max)
    }
}

/// Settings of a [`Connection`]. Start from [`ConnectionConfig::new`].
#[derive(Clone)]
pub struct ConnectionConfig {
    /// This client (spec §1: one per installation for the app, one per agent).
    pub client: ClientId,
    /// Presence to publish as soon as the link is up (and again after every
    /// reconnect); change it later with [`Connection::set_presence`].
    pub presence: Option<PresenceState>,
    /// Called from background threads (never from inside a call on the
    /// [`Connection`]) whenever the connection wants a [`Connection::pump`]:
    /// something arrived, a connect attempt finished, a retry or keep-alive is
    /// due, a close finished, a pump could not take everything that arrived,
    /// the link's notes changed (a shared-folder log started or finished
    /// being rewritten, or cannot be written: [`Connection::link_notes`]),
    /// a backlog the session held sends back for drained, a stall shown as
    /// unsynced ([`io_stall`](Self::io_stall)) ended.
    /// It must not block. Hook it to something that runs a pump even when the
    /// window draws no frames (minimized, covered): an event-loop wake-up the
    /// shell handles without a repaint, not only egui's `request_repaint`. A
    /// hub drops a client it hears nothing from for 60 s, and `Hello`s and
    /// heartbeats only go out in `pump` (`docs/spec/sync.md` 7.9).
    pub wake: Arc<dyn Fn() + Send + Sync>,
    /// Session settings; `None`: [`Target::session_config`]. `client` is
    /// replaced by the one above. [`SessionConfig::send_data`] is turned off
    /// while the remote grants [`Access::Read`] ([`Connection::access`]);
    /// `false` here keeps it off whatever the access (a viewer).
    pub session: Option<SessionConfig>,
    pub backoff: Backoff,
    /// Shared-folder settings.
    pub folder: DirConfig,
    /// How often a link's I/O thread looks for incoming messages; `None`: 2 ms
    /// for hubs, 10 ms for shared folders.
    pub io_tick: Option<Duration>,
    /// Edits handed to a link whose I/O thread has been stuck this long in
    /// one read or write (a NAS that does not answer) while they wait count
    /// as unsynced ([`ConnectionStatus::unsynced`]).
    pub io_stall: Duration,
    /// A connect attempt still not online after this long is reported as
    /// [`ConnectionState::Unresponsive`] (it keeps waiting). Hubs: not before
    /// `2 × hub_timeout` plus a second either, because until then the
    /// attempt ends on its own timeouts (a hub that does not answer is
    /// reported [`ConnectionState::Offline`] with the reason, not "not
    /// responding" for a moment before that).
    pub unresponsive_after: Duration,
    /// Hubs: timeout of each connect step (TCP connect, handshake).
    #[cfg(feature = "hub")]
    pub hub_timeout: Duration,
    /// Hubs: message size, write-buffer and stall limits of the link
    /// ([`HubLimits::default`]: 256 MiB messages both ways; a hub that says
    /// in the handshake it takes less is sent at most that,
    /// [`HubTransport::max_message_size`]). The session's
    /// flow control is its own `max_backlog`, counted over the link's whole
    /// backlog (its I/O thread's queue and the WebSocket's write buffer).
    #[cfg(feature = "hub")]
    pub hub_limits: HubLimits,
    /// Hubs: a link on which not a byte arrived for this long is lost (the hub
    /// says `Hello` every 5 seconds; a hub that lost power or a dropped VPN
    /// sends no reset, and TCP may take many minutes to notice). `None`:
    /// never.
    #[cfg(feature = "hub")]
    pub hub_idle_timeout: Option<Duration>,
}

impl ConnectionConfig {
    pub fn new(client: ClientId, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        ConnectionConfig {
            client,
            presence: None,
            wake,
            session: None,
            backoff: Backoff::default(),
            folder: DirConfig::default(),
            io_tick: None,
            io_stall: Duration::from_secs(5),
            unresponsive_after: Duration::from_secs(10),
            #[cfg(feature = "hub")]
            hub_timeout: Duration::from_secs(10),
            #[cfg(feature = "hub")]
            hub_limits: HubLimits::default(),
            #[cfg(feature = "hub")]
            hub_idle_timeout: Some(Duration::from_secs(20)),
        }
    }
}

impl std::fmt::Debug for ConnectionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionConfig")
            .field("client", &self.client)
            .field("presence", &self.presence)
            .field("session", &self.session)
            .field("backoff", &self.backoff)
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

/// Why a connection stopped retrying on its own schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Failure {
    /// The hub refused the token (HTTP 401): ask for another one.
    BadToken,
    /// The token may not open this project (HTTP 403).
    NoAccess,
    /// No such project on the hub, and the token may not create it (HTTP 404,
    /// read-only tokens).
    NoSuchProject,
    /// Another session with the same client ID is attached to this folder (on
    /// this machine, or another one where the lock works over the share).
    ClientIdInUse,
    /// Another refusal that retrying does not fix: the HTTP status (e.g. 400,
    /// invalid project ID).
    Refused(u16),
    /// The target itself is unusable: an invalid or unsupported URL.
    BadTarget,
    /// Our `Hello` does not fit in one message on this link (it lists every
    /// document): the hub's limit for this connection is too small for the
    /// project (e.g. its `read_only_max_message_kib` for read-only tokens).
    /// Retrying does not help; the hub's administrator can raise the limit
    /// (#1056).
    LimitTooSmall,
    /// Nobody shares the project folder yet and this user may not write in it
    /// ([`SyncError::NotShared`], [`DirConfig::first`]): there is nobody to
    /// edit it with.
    NotShared,
}

/// Where a connection stands.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectionState {
    /// A connect attempt is running, or the link is up and the remote has not
    /// said what it has yet.
    Connecting,
    /// Still connecting after [`ConnectionConfig::unresponsive_after`] (since
    /// `since`): the shared folder or the hub does not answer, e.g. a NAS
    /// that hangs while the folder is opened or scanned, or while our
    /// previous link to it lets go (for hubs only past the connect's own
    /// timeouts, see there). Show "not responding"; the attempt keeps
    /// waiting (nothing is lost, local edits stay unsynced), never on the
    /// thread that pumps, and the state moves on once it is done.
    /// [`Connection::retry`] does nothing meanwhile (another attempt would
    /// wait for the same NAS).
    Unresponsive { since: Instant },
    /// In sync: edits go out and come in as they happen.
    Online { since: Instant },
    /// The link failed; edits stay local. Retries in `retry_in` (counting down
    /// while nothing else changes; [`ConnectionStatus::generation`] does not
    /// change with it).
    Offline { retry_in: Duration, error: String },
    /// Needs attention: retried only by [`Connection::retry`] or every
    /// [`Backoff::failed_retry`].
    Failed { failure: Failure, reason: String },
}

/// What the status bar shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionStatus {
    pub state: ConnectionState,
    /// The last access level the remote granted ([`Access::Unknown`] before
    /// the first link).
    pub access: Access,
    /// Some local edits are not known to have reached the remote: not sent
    /// yet (offline, read-only, held back by `min_send_interval`), not
    /// confirmed since the last reconnect, handed to a link that failed
    /// before the remote confirmed them, waiting on a link whose I/O is
    /// stuck ([`ConnectionConfig::io_stall`]), taken by a link that does
    /// not write them, or not yet ([`Connection::link_notes`], `not_written`:
    /// a shared-folder log of a newer format, one being rewritten from a
    /// snapshot, or one whose snapshot is too large), or not sent because a
    /// document's changes do not fit in one message on the link
    /// ([`SyncSession::too_large`] via [`Connection::session`]; reported in
    /// [`ConnectionOutcome::errors`] when skipped), or on a branch the remote
    /// is too old to be sent ([`branches_withheld`](Self::branches_withheld))
    /// with ops it does not have of the main line (edits on the branch: no
    /// retry sends them, they are only here until the hub is upgraded).
    pub unsynced: bool,
    /// The remote said a protocol too old for branches (a hub that was not
    /// upgraded), and the project has branches: their documents are never
    /// sent on this link ([`SyncSession::withholds_branches`]), only the
    /// history that lists them. Show "this hub is too old to sync branches;
    /// changes on branches stay on this computer" (spec 7.9). Edits on a
    /// branch keep [`unsynced`](Self::unsynced) set; a branch never edited
    /// does not once the main line is synced. Offline, the last link's;
    /// false on a new link until its remote's `Hello`.
    pub branches_withheld: bool,
    /// Others online (0 unless online).
    pub peers: usize,
    /// Increases whenever any of the above changes (the countdown in
    /// `Offline::retry_in` aside), someone's presence changes, or whether
    /// ours reaches the others ([`Connection::presence_too_large`]): redraw
    /// when it differs from the one last drawn.
    pub generation: u64,
}

/// What one [`Connection::pump`] did.
#[derive(Debug, Default)]
pub struct ConnectionOutcome {
    /// Events of remote imports into the documents, in order (also broadcast
    /// through `Stage::subscribe`; never in an undo stack).
    pub events: Vec<StageEvent>,
    /// Documents the remote has that the local set lacks, e.g. a sublayer a
    /// collaborator created (spec 2.5): add it to the stack, the next pumps
    /// fetch its contents. Reported again with every remote `Hello` until
    /// added.
    pub unknown_docs: Vec<DocKey>,
    /// Someone came online, went offline or changed their presence (also
    /// when the link went up or down).
    pub presence_changed: bool,
    /// [`ConnectionStatus`] changed (its `generation` increased).
    pub status_changed: bool,
    /// Problems with single messages or documents; the link is still
    /// usable (the session's [`PumpOutcome::errors`](crate::PumpOutcome::errors)):
    /// received data that could not be imported (corrupt payload, unknown
    /// type, model error), a document that could not be exported, or one
    /// whose changes do not fit in one message on this link
    /// ([`SyncError::MessageTooLarge`]). That one is reported when it is
    /// skipped, then not sent: it stays unsynced
    /// ([`ConnectionStatus::unsynced`], [`Closing::unsynced`]) and
    /// `session().too_large(docs)` lists it ([`SyncSession::too_large`]). It
    /// is tried again only when it may fit now (the remote got more of it
    /// another way, or the document was replaced; spec 2.4 step 3), and
    /// reported again if it still does not; every reconnect starts over (a
    /// new link may take more), so it is reported again then too. A snapshot
    /// answer that does not fit is only reported, once per link. So show
    /// what `session().too_large(docs)` lists, e.g. "this layer is too large
    /// to sync through the hub", rather than one notice per error. Our
    /// presence that does not fit (a very long selection; no `doc`) is
    /// reported once, and again only after a smaller one (or "left") went
    /// out or after a reconnect, not for a changed one that still does not
    /// fit: show [`Connection::presence_too_large`] instead.
    pub errors: Vec<SyncError>,
}

/// A link a worker made, ready to be adopted on the stage thread.
struct Link {
    transport: ThreadedTransport,
    access: Access,
    /// A shared folder with `updates/` in it ([`DirTransport::has_updates`]):
    /// later connects to it are [`DirConfig::rejoin`]s.
    has_updates: bool,
    /// Until adopted, nobody may be going to use the link (the connection was
    /// closed or dropped meanwhile): a folder link counts as being let go.
    /// Dropped after `transport` (field order).
    _releasing: Releasing,
}

/// Folder links of this process that are being let go on a background
/// thread (dropped, closed, or made by a connect attempt nobody waits for any
/// more), by folder and client ID. Until one is gone it may still hold
/// `updates/<client>.lock`, and dropping it may wait for a slow NAS: a connect
/// to the same folder as the same client waits for it (it is not another
/// session, spec 7.4).
static RELEASING: Mutex<Vec<(PathBuf, ClientId)>> = Mutex::new(Vec::new());
static RELEASED: Condvar = Condvar::new();

fn releasing() -> MutexGuard<'static, Vec<(PathBuf, ClientId)>> {
    RELEASING.lock().unwrap()
}

/// One entry of [`RELEASING`] while it lives (nothing for hub targets).
struct Releasing(Option<(PathBuf, ClientId)>);

impl Releasing {
    fn new(target: &Target, client: &ClientId) -> Releasing {
        match target {
            Target::Folder(path) => {
                let key = (path.clone(), client.clone());
                releasing().push(key.clone());
                Releasing(Some(key))
            }
            #[cfg(feature = "hub")]
            Target::Hub { .. } => Releasing(None),
        }
    }

    /// Block until no link of this process to `path` as `client` is being
    /// let go (connect workers only).
    fn wait(path: &Path, client: &ClientId) {
        let mut list = releasing();
        while list.iter().any(|(p, c)| p == path && c == client) {
            list = RELEASED.wait(list).unwrap();
        }
    }
}

impl Drop for Releasing {
    fn drop(&mut self) {
        let Some(key) = self.0.take() else {
            return;
        };
        let mut list = releasing();
        if let Some(i) = list.iter().position(|k| *k == key) {
            list.swap_remove(i);
        }
        drop(list);
        RELEASED.notify_all();
    }
}

/// What a connect worker needs (everything but the target).
struct Worker {
    client: ClientId,
    folder: DirConfig,
    /// Shared folders: join read-only when our lock file is denied, even if
    /// `updates/` can be written (it was denied [`LOCK_DENIED_ATTEMPTS`]
    /// times in a row).
    read_only_if_denied: bool,
    io_tick: Option<Duration>,
    #[cfg(feature = "hub")]
    hub_timeout: Duration,
    #[cfg(feature = "hub")]
    hub_limits: HubLimits,
    #[cfg(feature = "hub")]
    hub_idle_timeout: Option<Duration>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// I/O errors that may mean "you may not write here" (or a lock file that
/// is being deleted, see [`folder_writable`]).
pub(crate) fn read_only_error(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
    )
}

/// Open the shared folder for writing (blocks).
fn open_folder(
    path: &Path,
    client: &ClientId,
    config: &DirConfig,
) -> Result<DirTransport, SyncError> {
    #[cfg(test)]
    if fault::deny_open(path) {
        let lock = path.join("updates").join(format!("{client}.lock"));
        return Err(SyncError::io(&lock)(
            std::io::ErrorKind::PermissionDenied.into(),
        ));
    }
    DirTransport::open(path, client.clone(), config.clone())
}

/// Whether `client` may write in the folder: a file of its own can be created
/// in `updates/` (blocks). [`DirTransport::open`] failing with access denied
/// does not tell: on Windows and SMB shares served by it, opening a lock file
/// that is "delete pending" (another client's cleanup deleted it while
/// holding it open, spec 4.7) fails that way too, also after `open`'s wait.
fn folder_writable(path: &Path, client: &ClientId) -> std::io::Result<bool> {
    #[cfg(test)]
    if fault::deny_probe(path) {
        return Ok(false);
    }
    DirTransport::probe_writable(path, client)
}

/// Whether a folder linked read-only can be linked writable now (blocks):
/// a file of our own can be created in `updates/`, and our lock file, if
/// there is one, can be opened for writing. The second is what failed when
/// the folder was joined read-only after [`LOCK_DENIED_ATTEMPTS`]; without
/// it such a link would be found writable, connect again, fail on the lock
/// and scan the folder again every [`Backoff::failed_retry`].
fn folder_writable_again(path: &Path, client: &ClientId) -> bool {
    if !matches!(folder_writable(path, client), Ok(true)) {
        return false;
    }
    #[cfg(test)]
    if fault::deny_lock(path) {
        return false;
    }
    matches!(DirTransport::probe_lock(path, client), Ok(true))
}

/// Test faults of shared folders, by path: [`DirTransport::open`] failing
/// with access denied (a lock file that stays delete pending, or cannot be
/// opened at all), creating any file in `updates/` failing too (a folder
/// this user cannot write), and our lock file failing to open for writing
/// when the write check tries it.
#[cfg(test)]
mod fault {
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};

    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Denied {
        /// This many more `open`s fail (`u32::MAX`: every one).
        pub open: u32,
        /// The write probe fails.
        pub probe: bool,
        /// The write check finds our lock file cannot be opened.
        pub lock: bool,
    }

    static FOLDERS: Mutex<Vec<(PathBuf, Denied)>> = Mutex::new(Vec::new());

    fn folders() -> MutexGuard<'static, Vec<(PathBuf, Denied)>> {
        FOLDERS.lock().unwrap()
    }

    pub(super) fn set(path: &Path, denied: Denied) {
        let mut list = folders();
        list.retain(|(p, _)| p != path);
        list.push((path.to_owned(), denied));
    }

    pub(super) fn deny_open(path: &Path) -> bool {
        let mut list = folders();
        let Some((_, d)) = list.iter_mut().find(|(p, _)| p == path) else {
            return false;
        };
        if d.open == 0 {
            return false;
        }
        if d.open != u32::MAX {
            d.open -= 1;
        }
        true
    }

    pub(super) fn deny_probe(path: &Path) -> bool {
        folders().iter().any(|(p, d)| p == path && d.probe)
    }

    pub(super) fn deny_lock(path: &Path) -> bool {
        folders().iter().any(|(p, d)| p == path && d.lock)
    }
}

impl Worker {
    /// The blocking part: open the folder or connect to the hub, find out the
    /// access level, start the link's I/O thread.
    fn connect(&self, target: &Target) -> Result<Link, SyncError> {
        let wake = self.wake.clone();
        let wake = move || wake();
        match target {
            Target::Folder(path) => {
                let client = self.client.clone();
                // Our own links to this folder let go of the lock first.
                Releasing::wait(path, &client);
                // Write access = we can create our lock file in `updates/`.
                // Denied: read-only only if we cannot create another file
                // there either; otherwise it was the lock file (one being
                // deleted), and a later attempt gets it. Unless it was
                // denied a few times in a row already: then it stays so.
                let (dir, access) = match open_folder(path, &client, &self.folder) {
                    Ok(dir) => (dir, Access::Write),
                    Err(e) => {
                        let denied =
                            matches!(&e, SyncError::Io { source, .. } if read_only_error(source));
                        let read_only = denied
                            && (self.read_only_if_denied
                                || matches!(folder_writable(path, &client), Ok(false)));
                        if !read_only {
                            return Err(e);
                        }
                        let dir = DirTransport::open_read_only(path, client, self.folder.clone())?;
                        (dir, Access::Read)
                    }
                };
                let tick = self.io_tick.unwrap_or(FOLDER_TICK);
                let has_updates = dir.has_updates();
                Ok(Link {
                    transport: if self.folder.live {
                        ThreadedTransport::folder(dir, tick, self.wake.clone())
                    } else {
                        ThreadedTransport::try_spawn(dir, tick, wake)
                    }
                    .map_err(SyncError::io(path))?,
                    access,
                    has_updates,
                    _releasing: Releasing::new(target, &self.client),
                })
            }
            #[cfg(feature = "hub")]
            Target::Hub { url, token } => {
                let mut hub = HubTransport::connect_with(
                    url,
                    token.as_deref(),
                    self.hub_timeout,
                    self.hub_limits,
                )?;
                hub.set_idle_timeout(self.hub_idle_timeout);
                let mut access = hub.access();
                if access == Access::Unknown {
                    // A hub that does not say in the handshake (bae-hub
                    // 0.0.1): ask its status endpoint, still on this thread.
                    access = crate::hub::status_access(url, token.as_deref(), self.hub_timeout);
                }
                let tick = self.io_tick.unwrap_or(HUB_TICK);
                Ok(Link {
                    transport: ThreadedTransport::try_spawn(hub, tick, wake)
                        .map_err(SyncError::io(std::path::Path::new(url)))?,
                    access,
                    has_updates: false,
                    _releasing: Releasing(None),
                })
            }
        }
    }
}

enum Phase {
    /// A worker is connecting; its result arrives here.
    Connecting {
        rx: Receiver<Result<Link, SyncError>>,
    },
    /// A link is up. `since`: when the remote first said what it has.
    Linked {
        transport: ThreadedTransport,
        adopted: Instant,
        since: Option<Instant>,
    },
    Offline {
        retry_at: Instant,
        error: String,
    },
    Failed {
        failure: Failure,
        reason: String,
        retry_at: Option<Instant>,
    },
    /// Only while closing or dropping.
    Closed,
}

/// `transport`'s notes and their `notes_seq`, if that moved since `seen`.
fn fresh_notes(transport: &ThreadedTransport, seen: u64) -> Option<(u64, LinkNotes)> {
    let seq = transport.notes_seq();
    (seq != seen).then(|| (seq, transport.notes()))
}

/// Whether a shared folder linked read-only can be written now (spec 7.5).
enum WriteCheck {
    /// Not linked read-only to a folder, or no checks (`failed_retry` is
    /// `None`).
    Idle,
    /// Check at this time.
    At(Instant),
    /// A background thread is checking.
    Running(Receiver<bool>),
}

/// Everything [`ConnectionStatus::generation`] tracks.
#[derive(Clone, Debug, PartialEq)]
struct StatusKey {
    state: u8,
    since: Option<Instant>,
    retry_at: Option<Instant>,
    text: String,
    failure: Option<Failure>,
    access: Access,
    unsynced: bool,
    peers: usize,
    /// Changes of [`Connection::link_notes`].
    notes: u64,
    presence_too_large: bool,
    branches_withheld: bool,
}

/// Calls `wake` at the earliest deadline it was given: pumps that are due
/// while the app is idle (a retry, edits held back by `min_send_interval`,
/// `Hello`s and presence heartbeats, which keep a hub from dropping us).
///
/// It only keeps the earliest deadline: every wake leads to a pump, and every
/// pump arms the next one.
struct Alarm {
    tx: Sender<Instant>,
    /// The deadline the thread will wake at, until it did.
    armed: Arc<Mutex<Option<Instant>>>,
}

fn lock_armed(armed: &Mutex<Option<Instant>>) -> MutexGuard<'_, Option<Instant>> {
    armed.lock().unwrap()
}

impl Alarm {
    fn spawn(wake: Arc<dyn Fn() + Send + Sync>) -> Alarm {
        let (tx, rx) = mpsc::channel::<Instant>();
        let armed = Arc::new(Mutex::new(None));
        let fired = armed.clone();
        // Without the thread (none could be started), wakes only come from
        // the links and `set` fails quietly: the app's own frames still pump.
        let _ = std::thread::Builder::new()
            .name("bae-sync-alarm".into())
            .spawn(move || {
                let mut next: Option<Instant> = None;
                loop {
                    let got = match next {
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                        Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
                    };
                    match got {
                        Ok(t) => next = Some(next.map_or(t, |n| n.min(t))),
                        Err(RecvTimeoutError::Timeout) => {
                            if let Some(t) = next.take() {
                                let mut armed = lock_armed(&fired);
                                match *armed {
                                    // From now on `set` arms again, whatever
                                    // it skipped because this deadline was
                                    // earlier.
                                    Some(a) if a <= t => *armed = None,
                                    // Armed later after all (a `set` came
                                    // between, merged into this deadline):
                                    // still due, or it stays armed for good.
                                    Some(a) => next = Some(a),
                                    None => {}
                                }
                            }
                            wake();
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            });
        Alarm { tx, armed }
    }

    /// Wake at `at`, or earlier if an earlier wake is armed already (the pump
    /// after it arms `at` again).
    fn set(&self, at: Instant) {
        let mut armed = lock_armed(&self.armed);
        if armed.is_some_and(|t| t <= at) {
            return;
        }
        if self.tx.send(at).is_ok() {
            *armed = Some(at);
        }
    }
}

/// Shares or joins a project over a shared folder or a hub, driven from the
/// thread that owns the documents (spec §7).
///
/// - [`start`](Self::start) returns at once; a background thread connects.
/// - [`pump`](Self::pump) every frame or tick (and whenever `wake` is called):
///   never blocks. It adopts a finished connect attempt, exchanges messages,
///   and on a link failure goes offline and schedules a retry.
/// - [`status`](Self::status) for the status bar, [`access`](Self::access) to
///   grey out editing, presence passthrough ([`set_presence`](Self::set_presence),
///   [`presence`](Self::presence), [`editing_by_others`](Self::editing_by_others)).
/// - [`close`](Self::close) for a clean end: the last edits and a "left"
///   go out, the link closes on a background thread, [`Closing`] reports how
///   it went. Dropping without `close` just drops the link (on a background
///   thread, also one a connect attempt is still making).
///
/// Remote changes are imported with `Stage::import_updates` and never enter
/// an undo stack (spec §1).
pub struct Connection {
    target: Target,
    config: ConnectionConfig,
    session: SyncSession,
    /// [`SessionConfig::send_data`] as configured: the session sends data
    /// while this is set and the remote grants more than [`Access::Read`].
    send_data: bool,
    /// A shared folder linked read-only: whether it can be written now is
    /// checked every [`Backoff::failed_retry`].
    write_check: WriteCheck,
    /// When the current connect attempt started.
    attempt_started: Instant,
    /// Still connecting after `unresponsive_after` (as of the last pump).
    unresponsive: bool,
    phase: Phase,
    access: Access,
    /// Failed attempts in a row since the last stable link.
    failures: u32,
    /// First of the current run of "client ID in use" failures.
    in_use_since: Option<Instant>,
    /// Connect attempts in a row that failed on our own lock file in a
    /// shared folder we can write ([`LOCK_DENIED_ATTEMPTS`]).
    lock_denied: u32,
    /// A link to the shared folder had `updates/` in it: every later connect
    /// is a [`DirConfig::rejoin`], which does not take a folder without it
    /// (an empty mount point left by an unmounted share) for a new one.
    rejoin: bool,
    attempts: u64,
    unsynced: bool,
    /// The session holds local edits back ([`SyncSession::unsynced`]):
    /// for `min_send_interval`, or for flow control (`max_backlog`, also
    /// while the link is stuck with a large message queued). With a
    /// non-zero `min_send_interval` (folder links) the next pump is due
    /// when it has passed: flow control lets the session send again once
    /// the link's backlog is under `max_backlog`. With none (hub links)
    /// there is no such alarm, which would be due at once: the next pump
    /// comes when the link's I/O thread wakes the app (for the backlog,
    /// only once it is empty), a message arrives, or the next `Hello` or
    /// heartbeat is due. Not edits it sent that the link did not write
    /// ([`LinkNotes::not_written`]): pumping does not write those, and a
    /// change of the link's notes wakes the app itself. Nor edits handed
    /// to a stuck link ([`ConnectionConfig::io_stall`]): its I/O thread
    /// wakes the app once the stall ended ([`ThreadedTransport::stuck`]).
    /// Nor edits on branches a remote too old for them never gets
    /// ([`SyncSession::withholds_branches`]): no pump sends those.
    held_back: bool,
    /// [`ConnectionStatus::branches_withheld`] as of the last pump.
    branches_withheld: bool,
    /// The current (or last) link's [`Transport::notes`], copied when its
    /// `notes_seq` moved (`notes_seen`).
    raw_notes: LinkNotes,
    /// `raw_notes` as [`link_notes`](Self::link_notes) shows them: only
    /// documents the [`DocSet`] of the last pump or close holds.
    /// `notes_changes` counts their changes.
    link_notes: LinkNotes,
    notes_seen: u64,
    notes_changes: u64,
    generation: u64,
    shown: Option<StatusKey>,
    /// The thread dropping the last dead link; the next connect waits for it.
    retired: Option<JoinHandle<()>>,
    alarm: Alarm,
    /// Jitter source (xorshift64).
    rng: u64,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("target", &self.target)
            .field("client", &self.config.client)
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl Connection {
    /// Start connecting to `target` in the background. Returns at once.
    pub fn start(target: Target, config: ConnectionConfig) -> Connection {
        let mut session_config = config
            .session
            .clone()
            .unwrap_or_else(|| target.session_config(config.client.clone()));
        session_config.client = config.client.clone();
        let send_data = session_config.send_data;
        let mut session = SyncSession::new(session_config);
        if let Some(p) = config.presence.clone() {
            session.set_presence(p);
        }
        let alarm = Alarm::spawn(config.wake.clone());
        let rng = RandomState::new().hash_one(config.client.as_str()) | 1;
        let mut c = Connection {
            target,
            config,
            session,
            send_data,
            write_check: WriteCheck::Idle,
            attempt_started: Instant::now(),
            unresponsive: false,
            phase: Phase::Closed,
            access: Access::Unknown,
            failures: 0,
            in_use_since: None,
            lock_denied: 0,
            rejoin: false,
            attempts: 0,
            unsynced: false,
            held_back: false,
            branches_withheld: false,
            raw_notes: LinkNotes::default(),
            link_notes: LinkNotes::default(),
            notes_seen: 0,
            notes_changes: 0,
            generation: 0,
            shown: None,
            retired: None,
            alarm,
            rng,
        };
        c.connect_now(Instant::now());
        c.refresh(false);
        c
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn client(&self) -> &ClientId {
        &self.config.client
    }

    /// [`SessionConfig::import_budget`] from the next pump on: more while
    /// nobody would notice a late frame.
    pub fn set_import_budget(&mut self, budget: Option<Duration>) {
        self.session.config_mut().import_budget = budget;
    }

    /// The session (statistics, what the remote said); read-only.
    pub fn session(&self) -> &SyncSession {
        &self.session
    }

    /// Connect attempts started so far (diagnostics, tests).
    pub fn connect_attempts(&self) -> u64 {
        self.attempts
    }

    /// The last access level the remote granted ([`Access::Unknown`] before
    /// the first link). While [`Access::Read`], local edits are not sent; a
    /// shared folder linked read-only is checked every
    /// [`Backoff::failed_retry`] and linked again, writable, once it can be
    /// written.
    pub fn access(&self) -> Access {
        self.access
    }

    /// Online: the link is up and the remote said what it has.
    pub fn is_online(&self) -> bool {
        matches!(self.phase, Phase::Linked { since: Some(_), .. })
    }

    /// Increases whenever [`status`](Self::status) or
    /// [`link_notes`](Self::link_notes) change, someone's presence changes,
    /// or [`presence_too_large`](Self::presence_too_large) changes.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// What the current link works around without failing (the last link's
    /// while offline; empty before the first; spec 4.3):
    ///
    /// - `last_error`: its last skipped problem (e.g. a shared-folder log it
    ///   could not read).
    /// - `not_written`: documents it does not write, or not yet, and why
    ///   ([`NotWritten`](crate::NotWritten)): our shared-folder log of them
    ///   is of a newer format version (after a downgrade), is being
    ///   rewritten from a snapshot (usually for a poll or two), or needs a
    ///   rewrite from a snapshot larger than a log record. Their edits that
    ///   the remote did not show it has count as unsynced
    ///   ([`ConnectionStatus::unsynced`], [`Closing::unsynced`]) until they
    ///   are written, and closing the link fails while one is being
    ///   rewritten, its snapshot is too large, or it is of a newer format
    ///   and edits to it were sent.
    /// - `not_compacted`: documents whose log is written but not compacted
    ///   because their snapshot is larger than a log record (only a hint).
    ///
    /// `not_written` and `not_compacted` list only documents the [`DocSet`]
    /// of the last [`pump`](Self::pump) or [`close`](Self::close) holds
    /// (its `doc_keys`): not a deleted branch or a sublayer removed from
    /// the stack, which the link may still know of, and again once it is
    /// back. `last_error` is shown as it is.
    ///
    /// Show them, e.g. "changes to these layers are not saved to the shared
    /// folder: open the project with the newer BAE" or "this layer is too
    /// large to save to the shared folder". A change bumps
    /// [`generation`](Self::generation).
    pub fn link_notes(&self) -> &LinkNotes {
        &self.link_notes
    }

    /// Copy the current link's notes if they changed.
    fn take_notes(&mut self) {
        let fresh = match &self.phase {
            Phase::Linked { transport, .. } => fresh_notes(transport, self.notes_seen),
            _ => None,
        };
        self.keep_notes(fresh);
        // The next link is to the file where it is now.
        if let (Target::Folder(path), Some(now)) = (&mut self.target, &self.raw_notes.file.moved_to)
        {
            path.clone_from(now);
        }
    }

    fn keep_notes(&mut self, fresh: Option<(u64, LinkNotes)>) {
        if let Some((seq, notes)) = fresh {
            self.notes_seen = seq;
            self.raw_notes = notes;
        }
    }

    /// Show the link's notes of the documents in `held` (the `DocSet`'s
    /// keys), on every pump, offline too: the documents can change while
    /// the notes do not, and a dead link's last notes must not keep a
    /// deleted branch listed either.
    fn show_notes(&mut self, held: &BTreeSet<DocKey>) {
        let shown = LinkNotes {
            last_error: self.raw_notes.last_error.clone(),
            not_written: (self.raw_notes.not_written.iter())
                .filter(|(doc, _)| held.contains(doc))
                .cloned()
                .collect(),
            updates_too_large: (self.raw_notes.updates_too_large.iter())
                .filter(|doc| held.contains(*doc))
                .cloned()
                .collect(),
            not_compacted: (self.raw_notes.not_compacted.iter())
                .filter(|doc| held.contains(*doc))
                .cloned()
                .collect(),
            unread: self.raw_notes.unread.clone(),
            file: self.raw_notes.file.clone(),
        };
        if shown != self.link_notes {
            self.link_notes = shown;
            self.notes_changes += 1;
        }
    }

    /// The session's unsynced documents and those of
    /// [`not_written`](Self::not_written).
    fn unsynced_docs(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        let mut out = self.session.unsynced(docs);
        for doc in self.not_written(docs) {
            if !out.contains(&doc) {
                out.push(doc);
            }
        }
        out
    }

    /// Documents of [`LinkNotes::not_written`] (whatever the reason) with
    /// local ops the remote did not show it has: the session counted them
    /// as delivered when it sent them, but they were not written (yet).
    fn not_written(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        let confirmed = self.session.remote_versions();
        self.link_notes
            .not_written
            .iter()
            .map(|(doc, _)| doc)
            .filter(|doc| {
                docs.version(doc).is_some_and(|local| {
                    !local.is_empty()
                        && !confirmed
                            .and_then(|c| c.get(*doc))
                            .is_some_and(|theirs| theirs.includes_vv(&local))
                })
            })
            .cloned()
            .collect()
    }

    /// While online, our presence does not fit in one message on the link
    /// ([`SyncSession::presence_too_large`]): it is not sent, so the others
    /// see our last presence that fitted (an older selection) until it
    /// expires (`presence_ttl`), then not us, until a smaller one fits. A
    /// change of it changes [`ConnectionStatus::generation`].
    pub fn presence_too_large(&self) -> bool {
        self.is_online() && self.session.presence_too_large()
    }

    /// Documents of `docs` the remote has ops of that we lack, while online
    /// ([`SyncSession::behind`]); empty otherwise (after a link failure the
    /// session still answers for the old link). Usually on their way: they
    /// leave the list as they arrive, which on a first sync of a large
    /// project over a slow link takes as long as the transfer. One that
    /// stays listed may not be coming on this link, e.g. it does not fit in
    /// one message from the hub to us (only the hub knows, and logs it):
    /// [`status`](Self::status) still says online, and `unsynced` is only
    /// about local edits. See [`SyncSession::behind`] for when to show a
    /// document as not received.
    pub fn behind(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        if self.is_online() {
            self.session.behind(docs)
        } else {
            Vec::new()
        }
    }

    pub fn status(&self) -> ConnectionStatus {
        let state = match &self.phase {
            Phase::Linked {
                since: Some(since), ..
            } => ConnectionState::Online { since: *since },
            Phase::Offline { retry_at, error } => ConnectionState::Offline {
                retry_in: retry_at.saturating_duration_since(Instant::now()),
                error: error.clone(),
            },
            Phase::Failed {
                failure, reason, ..
            } => ConnectionState::Failed {
                failure: *failure,
                reason: reason.clone(),
            },
            Phase::Connecting { .. } | Phase::Linked { since: None, .. } if self.unresponsive => {
                ConnectionState::Unresponsive {
                    since: self.attempt_started,
                }
            }
            Phase::Connecting { .. } | Phase::Linked { since: None, .. } | Phase::Closed => {
                ConnectionState::Connecting
            }
        };
        ConnectionStatus {
            state,
            access: self.access,
            unsynced: self.unsynced,
            branches_withheld: self.branches_withheld,
            peers: self.peer_count(),
            generation: self.generation,
        }
    }

    /// Exchange messages without blocking. Call it every frame or tick, and
    /// whenever `wake` was called. Adopts a link a worker finished, imports
    /// what arrived, sends local edits the remote lacks (not while
    /// [`Access::Read`]); on a link failure goes offline and schedules a retry.
    pub fn pump(&mut self, docs: &mut dyn DocSet) -> ConnectionOutcome {
        let now = Instant::now();
        let mut out = ConnectionOutcome::default();
        self.advance(now);
        let mut failed = None;
        let mut stuck = false;
        if let Phase::Linked {
            transport, since, ..
        } = &mut self.phase
        {
            match self.session.pump(docs, transport) {
                Ok(o) => {
                    if since.is_none() && self.session.is_connected() {
                        *since = Some(now);
                    }
                    if o.received >= self.session.config().max_messages_per_pump
                        || self.session.pending_snapshot_requests() > 0
                        || self.session.is_importing()
                    {
                        // More may be waiting (messages, or snapshot requests
                        // and imports left for later pumps); the link only
                        // wakes on news.
                        // Woken from the alarm thread, not from in here.
                        self.alarm.set(now);
                    }
                    out.events = o.events;
                    out.unknown_docs = o.unknown_docs;
                    out.errors = o.errors;
                    out.presence_changed = o.presence_changed;
                    // The link's I/O thread wakes us once it is unstuck.
                    stuck = transport.stuck(self.config.io_stall);
                }
                Err(e) => failed = Some(e),
            }
        } else if self.session.is_importing() {
            // The link was let go of in between.
            let o = self.session.finish_import(docs);
            out.events = o.events;
            out.unknown_docs = o.unknown_docs;
            out.errors = o.errors;
        }
        // After the pump: the link's thread copies its notes before it hands
        // on a message, so they are here with every message this pump took
        // (the shared folder's first scan, with its `Hello`).
        self.take_notes();
        let held: BTreeSet<DocKey> = docs.doc_keys().into_iter().collect();
        self.show_notes(&held);
        for doc in &self.link_notes.updates_too_large {
            self.session.not_taken(docs, doc);
        }
        if let Some(e) = failed {
            self.lost(e, now);
        }
        self.check_writable(now);
        self.unresponsive = self
            .connecting_since()
            .is_some_and(|t| now.saturating_duration_since(t) >= self.unresponsive_after());
        let unsynced = self.session.unsynced(docs);
        // Branch documents a remote too old for them never gets: no pump
        // sends them, so they are not held back (an alarm for them would
        // wake the app every `min_send_interval` for nothing), but their
        // edits are unsynced.
        let withheld = self.session.withholds_branches();
        self.held_back = unsynced.iter().any(|d| !(withheld && d.is_branch()));
        self.branches_withheld = withheld && held.iter().any(DocKey::is_branch);
        self.unsynced = stuck || !unsynced.is_empty() || !self.not_written(docs).is_empty();
        let (changed, presence) = self.refresh(out.presence_changed);
        out.status_changed = changed;
        out.presence_changed |= presence;
        self.schedule(now);
        out
    }

    /// Try again now: after a [`Failure`] (e.g. the token was fixed on the
    /// hub, the other session with our client ID quit), or to skip an offline
    /// wait. Does nothing while connecting or online.
    pub fn retry(&mut self) {
        let now = Instant::now();
        match self.phase {
            Phase::Failed { .. } => {
                self.failures = 0;
                self.connect_now(now);
            }
            Phase::Offline { .. } => self.connect_now(now),
            _ => return,
        }
        self.refresh(false);
    }

    /// Publish our presence (sent on the next pump while online, again after
    /// every reconnect, then as a heartbeat).
    pub fn set_presence(&mut self, state: PresenceState) {
        self.session.set_presence(state);
    }

    /// Tell the others we left (sent on the next pump).
    pub fn clear_presence(&mut self) {
        self.session.clear_presence();
    }

    /// Our current presence.
    pub fn local_presence(&self) -> Option<&PresenceState> {
        self.session.local_presence()
    }

    /// Everyone else who is online (empty unless online).
    pub fn presence(&self) -> Vec<PeerPresence> {
        if self.is_online() {
            self.session.presence()
        } else {
            Vec::new()
        }
    }

    /// Others who declared they are editing `path`, an ancestor or a
    /// descendant of it (empty unless online): show a hint, do not block.
    pub fn editing_by_others(&self, path: &PrimPath) -> Vec<PeerPresence> {
        if self.is_online() {
            self.session.editing_by_others(path)
        } else {
            Vec::new()
        }
    }

    /// End the connection cleanly without blocking: while online, say we
    /// left, import what arrived, and hand every local edit the remote lacks
    /// to a background thread (`flush`, ignoring `min_send_interval`; the
    /// data is exported here). That thread sends it with the session's flow
    /// control ([`SessionConfig::max_backlog`]), as the link takes it: all
    /// at once, a large upload held back by flow control could go over a hub
    /// link's `max_unsent` and fail although the hub was reading. Then it
    /// closes the link, which may take until the hub confirmed it read
    /// everything (up to `HubLimits::stall_timeout` without progress).
    /// [`Closing`] tells which documents had edits that could not be sent,
    /// and later whether the link delivered the rest.
    ///
    /// Pass the same [`DocSet`] as to [`pump`](Self::pump) (with branches,
    /// `ProjectDocs::with_lines`): the link is told the documents it holds
    /// ([`Transport::set_held_docs`]), and a shared folder's close then
    /// fails only for unwritten edits of those. A deleted branch's, or a
    /// removed sublayer's, are given up, as [`Closing::unsynced`] does.
    pub fn close(mut self, docs: &mut dyn DocSet) -> Closing {
        let held: BTreeSet<DocKey> = docs.doc_keys().into_iter().collect();
        // There is no later pump for what is left.
        self.session.config_mut().import_budget = None;
        self.session.finish_import(docs);
        let phase = std::mem::replace(&mut self.phase, Phase::Closed);
        let mut transport = match phase {
            Phase::Linked { transport, .. } => transport,
            other => {
                // Connecting: a link the worker may still deliver is dropped
                // on a background thread. Offline or failed: nothing to
                // close (what the dead link did not confirm is unsynced).
                let connecting = match other {
                    Phase::Connecting { rx } => Some(rx),
                    _ => None,
                };
                self.show_notes(&held);
                let unsynced = self.unsynced_docs(docs);
                let rx = self.let_go(connecting);
                return Closing {
                    unsynced,
                    result: rx.is_none().then_some(Ok(())),
                    rx,
                };
            }
        };
        self.session.clear_presence();
        // Before anything the last pump sends, so before the close.
        transport.set_held_docs(&held);
        // The last pump sends as usual (flow control included); what it held
        // back is collected here and sent by the closing thread.
        let mut rest = Collect::for_link(&transport);
        let sent = self
            .session
            .pump(docs, &mut transport)
            .and_then(|_| self.session.flush(docs, &mut rest))
            .map(|_| ());
        if sent.is_err() {
            // The link is gone: what it did not confirm may not have arrived.
            self.session.forget_unconfirmed();
        }
        let fresh = fresh_notes(&transport, self.notes_seen);
        self.keep_notes(fresh);
        self.show_notes(&held);
        let unsynced = self.unsynced_docs(docs);
        let pacing = Pacing {
            max_backlog: self.session.config().max_backlog,
            stall: self.close_stall(),
        };
        let (tx, rx) = mpsc::channel();
        let wake = self.config.wake.clone();
        let releasing = Releasing::new(&self.target, &self.config.client);
        let spawned = std::thread::Builder::new()
            .name("bae-sync-close".into())
            .spawn(move || {
                let paced = sent.and_then(|()| send_paced(&mut transport, rest.msgs, pacing));
                let closed = transport.close();
                drop(transport);
                drop(releasing);
                // The first error: a failed last pump means the link was
                // already gone.
                let _ = tx.send(paced.and(closed));
                wake();
            });
        match spawned {
            Ok(_) => Closing {
                unsynced,
                rx: Some(rx),
                result: None,
            },
            Err(e) => Closing {
                unsynced,
                rx: None,
                result: Some(Err(SyncError::Io {
                    path: PathBuf::new(),
                    source: e,
                })),
            },
        }
    }

    // ---- state machine ----

    /// Adopt a finished connect attempt, or start one that is due.
    fn advance(&mut self, now: Instant) {
        let finished = match &self.phase {
            Phase::Connecting { rx } => match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                // The worker panicked.
                Err(TryRecvError::Disconnected) => Some(Err(SyncError::Closed)),
            },
            Phase::Offline { retry_at, .. } if now >= *retry_at => {
                self.connect_now(now);
                None
            }
            Phase::Failed {
                retry_at: Some(t), ..
            } if now >= *t => {
                self.connect_now(now);
                None
            }
            _ => None,
        };
        match finished {
            Some(Ok(link)) => {
                // A new remote: both sides say what they have, then send
                // each other what is missing. Our presence goes out again.
                self.session.reset();
                self.session.config_mut().send_data = self.send_data && link.access.can_write();
                self.access = link.access;
                self.write_check = match (&self.target, link.access) {
                    (Target::Folder(_), Access::Read) => self.next_write_check(now),
                    _ => WriteCheck::Idle,
                };
                self.in_use_since = None;
                self.lock_denied = 0;
                self.rejoin |= link.has_updates;
                // Ours now: no longer counts as being let go.
                let Link {
                    transport,
                    _releasing: adopted,
                    ..
                } = link;
                drop(adopted);
                // The old link's notes go with it.
                self.raw_notes = LinkNotes::default();
                if !self.link_notes.is_empty() {
                    self.link_notes = LinkNotes::default();
                    self.notes_changes += 1;
                }
                self.notes_seen = 0;
                self.phase = Phase::Linked {
                    transport,
                    adopted: now,
                    since: None,
                };
            }
            Some(Err(e)) => {
                self.lock_denied = if self.lock_was_denied(&e) {
                    self.lock_denied.saturating_add(1)
                } else {
                    0
                };
                self.attempt_failed(e, now);
            }
            None => {}
        }
    }

    /// A connect attempt to a shared folder failed on our own lock file
    /// although `updates/` can be written: the worker reports access denied
    /// only then (otherwise it joins read-only).
    fn lock_was_denied(&self, e: &SyncError) -> bool {
        matches!(self.target, Target::Folder(_))
            && matches!(e, SyncError::Io { source, .. } if read_only_error(source))
    }

    fn connect_now(&mut self, now: Instant) {
        // An unusable URL stays unusable: no attempt, also not on `retry`.
        if let Err(e) = self.target.check() {
            self.phase = Phase::Failed {
                failure: Failure::BadTarget,
                reason: e.to_string(),
                retry_at: None,
            };
            return;
        }
        self.attempts += 1;
        self.attempt_started = now;
        self.unresponsive = false;
        let mut folder = self.config.folder.clone();
        folder.rejoin |= self.rejoin;
        folder.first &= !self.rejoin;
        let worker = Worker {
            client: self.config.client.clone(),
            folder,
            read_only_if_denied: self.lock_denied >= LOCK_DENIED_ATTEMPTS,
            io_tick: self.config.io_tick,
            #[cfg(feature = "hub")]
            hub_timeout: self.config.hub_timeout,
            #[cfg(feature = "hub")]
            hub_limits: self.config.hub_limits,
            #[cfg(feature = "hub")]
            hub_idle_timeout: self.config.hub_idle_timeout,
            wake: self.config.wake.clone(),
        };
        let target = self.target.clone();
        let retired = self.retired.take();
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("bae-sync-connect".into())
            .spawn(move || {
                if let Some(old) = retired {
                    let _ = old.join();
                }
                let result = worker.connect(&target);
                // The receiver is only dropped once it took the link (or on
                // a background thread after the connection was dropped).
                if tx.send(result).is_ok() {
                    (worker.wake)();
                }
            });
        match spawned {
            Ok(_) => self.phase = Phase::Connecting { rx },
            Err(e) => self.attempt_failed(
                SyncError::Io {
                    path: PathBuf::new(),
                    source: e,
                },
                now,
            ),
        }
    }

    /// A connect attempt or a link failed: offline with backoff, or failed
    /// if retrying will not help.
    fn attempt_failed(&mut self, e: SyncError, now: Instant) {
        let reason = e.to_string();
        let mut failure = classify(&e);
        if failure == Some(Failure::ClientIdInUse) {
            let since = *self.in_use_since.get_or_insert(now);
            if now.saturating_duration_since(since) < CLIENT_ID_GRACE {
                failure = None;
            }
        } else {
            self.in_use_since = None;
        }
        self.phase = match failure {
            Some(failure) => Phase::Failed {
                failure,
                reason,
                retry_at: self.config.backoff.failed_retry.map(|d| now + d),
            },
            None => {
                let delay = self.next_delay();
                Phase::Offline {
                    retry_at: now + delay,
                    error: reason,
                }
            }
        };
    }

    /// The link failed: drop it on a background thread, go offline. What
    /// was handed to it but not confirmed by the remote counts as unsynced
    /// again (it may never have arrived).
    fn lost(&mut self, e: SyncError, now: Instant) {
        let Phase::Linked {
            transport, adopted, ..
        } = std::mem::replace(&mut self.phase, Phase::Closed)
        else {
            return;
        };
        if now.saturating_duration_since(adopted) >= self.config.backoff.stable_after {
            self.failures = 0;
        }
        self.session.forget_unconfirmed();
        self.retire(transport);
        self.attempt_failed(e, now);
    }

    /// While linked read-only to a shared folder: every
    /// [`Backoff::failed_retry`], check on a background thread whether the
    /// folder can be written now (its permissions changed, our lock file can
    /// be opened again, or the link was made read-only when it should not
    /// have been; [`folder_writable_again`]); if so, connect again, writable.
    /// The edits made meanwhile then go out.
    fn check_writable(&mut self, now: Instant) {
        let path = match &self.target {
            Target::Folder(path) => path.clone(),
            #[cfg(feature = "hub")]
            Target::Hub { .. } => return,
        };
        if !matches!(self.phase, Phase::Linked { .. }) || self.access != Access::Read {
            self.write_check = WriteCheck::Idle;
            return;
        }
        self.write_check = match std::mem::replace(&mut self.write_check, WriteCheck::Idle) {
            WriteCheck::Idle => WriteCheck::Idle,
            WriteCheck::At(t) if now < t => WriteCheck::At(t),
            WriteCheck::At(_) => {
                let (tx, rx) = mpsc::channel();
                let client = self.config.client.clone();
                let wake = self.config.wake.clone();
                let spawned = std::thread::Builder::new()
                    .name("bae-sync-probe".into())
                    .spawn(move || {
                        let writable = folder_writable_again(&path, &client);
                        if tx.send(writable).is_ok() {
                            wake();
                        }
                    });
                match spawned {
                    Ok(_) => WriteCheck::Running(rx),
                    Err(_) => self.next_write_check(now),
                }
            }
            WriteCheck::Running(rx) => match rx.try_recv() {
                Ok(true) => {
                    self.reconnect(now);
                    WriteCheck::Idle
                }
                Ok(false) | Err(TryRecvError::Disconnected) => self.next_write_check(now),
                Err(TryRecvError::Empty) => WriteCheck::Running(rx),
            },
        };
    }

    fn next_write_check(&self, now: Instant) -> WriteCheck {
        self.config
            .backoff
            .failed_retry
            .map_or(WriteCheck::Idle, |d| WriteCheck::At(now + d))
    }

    /// Drop the link (off this thread) and connect again at once. Not a
    /// failure: the backoff stays as it is.
    fn reconnect(&mut self, now: Instant) {
        let Phase::Linked { transport, .. } = std::mem::replace(&mut self.phase, Phase::Closed)
        else {
            return;
        };
        self.session.forget_unconfirmed();
        self.retire(transport);
        self.connect_now(now);
    }

    /// Drop a link off this thread (`ThreadedTransport` joins its I/O thread,
    /// which may be in the middle of a read or write of the NAS).
    fn retire(&mut self, transport: ThreadedTransport) {
        let releasing = Releasing::new(&self.target, &self.config.client);
        self.on_retire_thread(move || {
            drop(transport);
            drop(releasing);
        });
    }

    /// The connection no longer waits for a connect attempt: the link it may
    /// still deliver (or already did, unadopted) is dropped on a background
    /// thread, never here.
    fn abandon(&mut self, rx: Receiver<Result<Link, SyncError>>) {
        self.on_retire_thread(move || drop(rx.recv()));
    }

    /// The connection is closed while `connecting`, or without a link: the link
    /// that attempt may still deliver is dropped as in
    /// [`abandon`](Self::abandon). Until then, or until the one that failed last
    /// is dropped, a shared folder looks as if we had the project open: that
    /// link holds our lock there, or is about to take it. Told on the returned
    /// channel once it does not (`None`: it does not now).
    fn let_go(
        &mut self,
        connecting: Option<Receiver<Result<Link, SyncError>>>,
    ) -> Option<Receiver<Result<(), SyncError>>> {
        let retiring = self.retired.as_ref().is_some_and(|t| !t.is_finished());
        let in_folder = matches!(self.target, Target::Folder(_));
        if connecting.is_none() && !(retiring && in_folder) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let wake = self.config.wake.clone();
        self.on_retire_thread(move || {
            if let Some(link) = connecting {
                drop(link.recv());
            }
            if tx.send(Ok(())).is_ok() {
                wake();
            }
        });
        in_folder.then_some(rx)
    }

    /// Run `f` on a background thread after the one before it.
    fn on_retire_thread(&mut self, f: impl FnOnce() + Send + 'static) {
        let previous = self.retired.take();
        self.retired = std::thread::Builder::new()
            .name("bae-sync-drop".into())
            .spawn(move || {
                if let Some(p) = previous {
                    let _ = p.join();
                }
                f();
            })
            .ok();
    }

    /// The next retry delay, with jitter; counts the failure.
    fn next_delay(&mut self) -> Duration {
        let backoff = &self.config.backoff;
        let base = backoff.delay(self.failures);
        self.failures = self.failures.saturating_add(1);
        // xorshift64
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        let r = (self.rng >> 11) as f64 / (1u64 << 53) as f64;
        let jitter = if backoff.jitter.is_finite() {
            backoff.jitter.clamp(0.0, 1.0)
        } else {
            0.0
        };
        base.mul_f64(1.0 - jitter * r)
    }

    fn peer_count(&self) -> usize {
        if self.is_online() {
            self.session.presence().len()
        } else {
            0
        }
    }

    fn key(&self) -> StatusKey {
        let (state, since, retry_at, text, failure) = match &self.phase {
            Phase::Linked { since: Some(s), .. } => (1, Some(*s), None, String::new(), None),
            Phase::Offline { retry_at, error } => (2, None, Some(*retry_at), error.clone(), None),
            Phase::Failed {
                failure,
                reason,
                retry_at,
            } => (3, None, *retry_at, reason.clone(), Some(*failure)),
            Phase::Connecting { .. } | Phase::Linked { since: None, .. } if self.unresponsive => {
                (4, Some(self.attempt_started), None, String::new(), None)
            }
            Phase::Connecting { .. } | Phase::Linked { since: None, .. } | Phase::Closed => {
                (0, None, None, String::new(), None)
            }
        };
        StatusKey {
            state,
            since,
            retry_at,
            text,
            failure,
            access: self.access,
            unsynced: self.unsynced,
            peers: self.peer_count(),
            notes: self.notes_changes,
            presence_too_large: self.presence_too_large(),
            branches_withheld: self.branches_withheld,
        }
    }

    /// Bump the generation if the status changed (or `presence_changed`).
    /// Returns (status changed, online-ness changed).
    fn refresh(&mut self, presence_changed: bool) -> (bool, bool) {
        let key = self.key();
        let was_online = self.shown.as_ref().is_some_and(|k| k.state == 1);
        let online_changed = was_online != (key.state == 1);
        let changed = self.shown.as_ref() != Some(&key);
        if changed || presence_changed {
            self.generation += 1;
            self.shown = Some(key);
        }
        (changed || presence_changed, online_changed)
    }

    /// Since when we have been connecting (the attempt runs, or the link is
    /// up and the remote has not said what it has); `None` otherwise.
    fn connecting_since(&self) -> Option<Instant> {
        match self.phase {
            Phase::Connecting { .. } | Phase::Linked { since: None, .. } => {
                Some(self.attempt_started)
            }
            _ => None,
        }
    }

    /// How long an attempt may go on before it counts as unresponsive
    /// ([`ConnectionConfig::unresponsive_after`]). A hub's attempt ends on
    /// its own timeouts (the TCP connect within `hub_timeout`, then each read
    /// and write of the handshake), so it counts only once it took longer
    /// than those allow; before, a hub that dropped our packets showed "not
    /// responding" for a few milliseconds right before every "offline".
    fn unresponsive_after(&self) -> Duration {
        match &self.target {
            Target::Folder(_) => self.config.unresponsive_after,
            #[cfg(feature = "hub")]
            Target::Hub { .. } => self.config.unresponsive_after.max(
                self.config
                    .hub_timeout
                    .saturating_mul(2)
                    .saturating_add(HUB_CONNECT_SLACK),
            ),
        }
    }

    /// When a connection that is still connecting becomes unresponsive, if
    /// that is still to come.
    fn unresponsive_at(&self, now: Instant) -> Option<Instant> {
        let at = self
            .connecting_since()?
            .checked_add(self.unresponsive_after())?;
        (at > now).then_some(at)
    }

    /// How long the closing thread waits for a backlog that does not go down
    /// ([`send_paced`]): a hub link's `stall_timeout` (its own check only
    /// counts what waits beyond its `max_backlog`, which may be larger than
    /// the session's); shared folders: as long as it takes, like their
    /// `close`.
    fn close_stall(&self) -> Option<Duration> {
        match &self.target {
            Target::Folder(_) => None,
            #[cfg(feature = "hub")]
            Target::Hub { .. } => Some(self.config.hub_limits.stall_timeout),
        }
    }

    /// Arm the alarm for the next pump that is due on its own.
    fn schedule(&self, now: Instant) {
        let at = match &self.phase {
            Phase::Linked { transport, .. } => {
                let c = self.session.config();
                let mut at = if self.held_back
                    && c.send_data
                    && self.session.is_connected()
                    && !c.min_send_interval.is_zero()
                {
                    // Edits held back by `min_send_interval`.
                    now + c.min_send_interval
                } else {
                    // `Hello`s and heartbeats (and others' presence expiry).
                    let every = c
                        .hello_interval
                        .map_or(c.presence_heartbeat, |h| h.min(c.presence_heartbeat));
                    now + every
                };
                // Sent edits wait for the link's I/O: unsynced once they
                // waited `io_stall`. Due at that instant (`stuck` reads the
                // same clock), not at `now` plus what is left as measured
                // here, after `now`: that was early by however long this
                // pump took, and a stall that reached `io_stall` between
                // `stuck` and here got no alarm at all (shown as synced
                // until the next heartbeat, and its end woke nothing).
                // `pump` asked `stuck` after `now`, so only a stall due
                // after `now` may have been missed: then the alarm is due
                // already, and the next pump sees it.
                if let Some(due) = transport
                    .stall_start()
                    .and_then(|since| since.checked_add(self.config.io_stall))
                    && due > now
                {
                    at = at.min(due);
                }
                if let WriteCheck::At(t) = self.write_check {
                    at = at.min(t);
                }
                if let Some(t) = self.unresponsive_at(now) {
                    at = at.min(t);
                }
                Some(at)
            }
            Phase::Offline { retry_at, .. } => Some(*retry_at),
            Phase::Failed { retry_at, .. } => *retry_at,
            // The attempt wakes us when it is done, or when it is reported
            // as unresponsive.
            Phase::Connecting { .. } => self.unresponsive_at(now),
            Phase::Closed => None,
        };
        if let Some(at) = at {
            self.alarm.set(at);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        match std::mem::replace(&mut self.phase, Phase::Closed) {
            Phase::Linked { transport, .. } => self.retire(transport),
            Phase::Connecting { rx } => self.abandon(rx),
            Phase::Offline { .. } | Phase::Failed { .. } | Phase::Closed => {}
        }
    }
}

/// Failures that retrying on a schedule does not fix.
fn classify(e: &SyncError) -> Option<Failure> {
    match e {
        SyncError::ClientIdInUse(_) => Some(Failure::ClientIdInUse),
        SyncError::NotShared { .. } => Some(Failure::NotShared),
        // Not a document's data (that is skipped, spec 2.4 step 3) nor our
        // presence (skipped too): the `Hello`, which the link cannot work
        // without (#1056).
        SyncError::MessageTooLarge { doc: None, .. } => Some(Failure::LimitTooSmall),
        SyncError::HubRefused { status, .. } => match *status {
            401 => Some(Failure::BadToken),
            403 => Some(Failure::NoAccess),
            404 => Some(Failure::NoSuchProject),
            // Timeout, rate limit: try again.
            408 | 429 => None,
            s @ 400..=499 => Some(Failure::Refused(s)),
            _ => None,
        },
        _ => None,
    }
}

/// What a session sends, kept instead of sent: [`Connection::close`] flushes
/// into it on the thread that owns the documents, the closing thread sends it.
/// Takes what the link takes ([`Transport::max_message_size`]), so a
/// document that does not fit is skipped by the session and stays unsynced
/// ([`Closing::unsynced`]) instead of failing the closing thread's send.
struct Collect {
    msgs: Vec<Collected>,
    max_message: Option<usize>,
}

#[derive(Debug)]
enum Collected {
    Message(Message),
    /// [`Transport::send_snapshot_of`].
    Snapshot(DocKey, LoroDoc),
}

impl Collect {
    fn for_link(link: &dyn Transport) -> Collect {
        Collect {
            msgs: Vec::new(),
            max_message: link.max_message_size(),
        }
    }
}

impl Transport for Collect {
    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        crate::transport::check_size(&msg, self.max_message)?;
        self.msgs.push(Collected::Message(msg));
        Ok(())
    }

    fn send_snapshot_of(&mut self, doc: &DocKey, source: &LoroDoc) -> bool {
        let takes = self.max_message.is_none();
        if takes {
            self.msgs
                .push(Collected::Snapshot(doc.clone(), source.clone()));
        }
        takes
    }

    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        Ok(None)
    }

    fn max_message_size(&self) -> Option<usize> {
        self.max_message
    }
}

/// How the closing thread sends what [`Connection::close`] flushed.
#[derive(Clone, Copy, Debug)]
struct Pacing {
    /// The session's flow control ([`SessionConfig::max_backlog`]).
    max_backlog: Option<usize>,
    /// Give up once the backlog did not go down for this long.
    stall: Option<Duration>,
}

/// Send `msgs` as the session would: before each, wait while more than
/// `max_backlog` waits in the link ([`Transport::backlog`]), so a link that
/// caps what may wait (a hub link's `max_unsent`) takes them all as long as
/// the peer reads. What arrives meanwhile is dropped (the session is gone);
/// a link that failed says so there, and the error is returned.
fn send_paced(
    transport: &mut ThreadedTransport,
    msgs: Vec<Collected>,
    pacing: Pacing,
) -> Result<(), SyncError> {
    for msg in msgs {
        if let Some(max) = pacing.max_backlog {
            let mut lowest = usize::MAX;
            let mut since = Instant::now();
            loop {
                while transport.recv()?.is_some() {}
                let backlog = transport.backlog();
                if backlog <= max {
                    break;
                }
                if backlog < lowest {
                    (lowest, since) = (backlog, Instant::now());
                } else if let Some(stall) = pacing.stall
                    && since.elapsed() >= stall
                {
                    return Err(SyncError::Hub(format!(
                        "the peer took nothing of our last edits for {:.0} s ({} KiB waiting)",
                        stall.as_secs_f32(),
                        backlog >> 10
                    )));
                }
                std::thread::sleep(CLOSE_POLL);
            }
        }
        match msg {
            Collected::Message(msg) => transport.send(msg)?,
            Collected::Snapshot(doc, source) => {
                if !transport.send_snapshot_of(&doc, &source) {
                    return Err(SyncError::Closed);
                }
            }
        }
    }
    Ok(())
}

/// A connection being closed ([`Connection::close`]).
#[derive(Debug)]
pub struct Closing {
    unsynced: Vec<DocKey>,
    rx: Option<Receiver<Result<(), SyncError>>>,
    result: Option<Result<(), SyncError>>,
}

impl Closing {
    /// Documents with local edits that were not handed to the link (or to
    /// the closing thread, which sends what flow control held back): closed
    /// while offline or connecting, read-only access, or the remote had not
    /// said what it has yet. Also those handed to a link that failed without
    /// the remote confirming them; a shared folder confirms only with its
    /// `Hello`s and what it reads of others, not our writes, so after a lost
    /// folder link this is every document edited on it (spec 7.4). And
    /// documents the link took edits of but does not write, or had not
    /// written yet, as its notes stood when [`Connection::close`] was
    /// called ([`LinkNotes::not_written`]: a log still being rewritten from
    /// a snapshot is listed although the closing may still write it, see
    /// [`try_result`](Self::try_result)); not those that the closing's own
    /// last writes leave unwritten (an update over the record limit, a
    /// write that failed, a log deleted underneath it), which only make
    /// [`try_result`](Self::try_result) an error. That error names one log
    /// the link did not write: a failed write's, if one failed (its error
    /// comes first), else the first document by key whose log is still
    /// being rewritten, then too large, then of a newer format, which may
    /// be one already listed here. And documents whose changes do not fit
    /// in one message on the link ([`SyncSession::too_large`]: the session
    /// skips them, also when flushing). And branch documents a remote too
    /// old for branches never gets ([`SyncSession::withholds_branches`])
    /// holding ops it does not have of the main line: edits on the branch,
    /// only here. Known at once. Warn before quitting when this is not empty
    /// or the link reports an error.
    pub fn unsynced(&self) -> &[DocKey] {
        &self.unsynced
    }

    /// How closing the link went, once it is done (does not block). An error
    /// means the last messages may not have arrived (the hub did not confirm,
    /// a shared-folder write failed). For a shared folder it also means that
    /// edits to a document were not written ([`LinkNotes::not_written`]):
    /// its log was still being rewritten when the link closed, the snapshot
    /// to rewrite it with is too large, or the log is of a newer format and
    /// edits to it were sent; only documents the [`DocSet`] passed to
    /// [`Connection::close`] holds count (a deleted branch's unwritten
    /// edits are given up, as [`unsynced`](Self::unsynced) does). `Ok` from
    /// a shared folder: every edit it took of those documents is written,
    /// so a document [`unsynced`](Self::unsynced) listed only because its
    /// log was being rewritten was written by the closing (documents listed
    /// for another reason, e.g. edits never handed to the link, are still
    /// not). A write that failed is an error whichever document it was for.
    pub fn try_result(&mut self) -> Option<&Result<(), SyncError>> {
        self.wait(Duration::ZERO)
    }

    /// [`try_result`](Self::try_result), waiting up to `timeout` (at app
    /// exit). `None`: still closing.
    pub fn wait(&mut self, timeout: Duration) -> Option<&Result<(), SyncError>> {
        if self.result.is_none()
            && let Some(rx) = &self.rx
        {
            match rx.recv_timeout(timeout) {
                Ok(r) => self.result = Some(r),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.result = Some(Err(SyncError::Closed)),
            }
        }
        self.result.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dir::LOCK_WAIT;
    use crate::docs::{DocSet, MemDocs};
    use crate::transport::{MemoryTransport, NotWritten};
    use bae_model::SublayerId;
    use bae_model::loro::{ExportMode, LoroDoc};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn quiet() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    /// A connection with no link of its own, for the test to put one in
    /// (its first connect attempt finds no folder and is dropped).
    fn bare(id: &str, wake: Arc<dyn Fn() + Send + Sync>) -> Connection {
        let mut c = Connection::start(
            Target::Folder(PathBuf::from("/nonexistent/bae/connection/test")),
            ConnectionConfig::new(ClientId::new(id).unwrap(), wake),
        );
        c.phase = Phase::Closed;
        c
    }

    fn linked(c: &mut Connection, transport: ThreadedTransport) {
        c.session.reset();
        c.phase = Phase::Linked {
            transport,
            adopted: Instant::now(),
            since: None,
        };
    }

    /// The inner transport of a link whose I/O thread gets stuck in `recv` (a
    /// NAS read that hangs) until `release` is sent to or dropped. `entered`
    /// hears when it is stuck; the first `recv` returns `first`. `_hold` lives
    /// as long as the transport (e.g. a folder lock).
    struct Stuck {
        first: Option<Message>,
        entered: mpsc::Sender<()>,
        release: Receiver<()>,
        _hold: Option<DirTransport>,
    }

    impl Transport for Stuck {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            if let Some(m) = self.first.take() {
                return Ok(Some(m));
            }
            let _ = self.entered.send(());
            let _ = self.release.recv();
            Ok(None)
        }
    }

    /// A link stuck in a read, and the sender that lets it go.
    fn stuck_link(
        first: Option<Message>,
        hold: Option<DirTransport>,
    ) -> (ThreadedTransport, mpsc::Sender<()>) {
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let stuck = Stuck {
            first,
            entered: entered_tx,
            release: release_rx,
            _hold: hold,
        };
        let transport = ThreadedTransport::spawn(stuck, Duration::from_millis(1), || {});
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the I/O thread got stuck");
        (transport, release)
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A local edit of `doc` (ops of a new peer).
    fn edit(docs: &mut MemDocs, doc: &DocKey, value: i64) {
        let d = LoroDoc::new();
        d.get_map("m").insert("v", value).unwrap();
        d.commit();
        docs.import(doc, &d.export(ExportMode::Snapshot).unwrap())
            .unwrap();
    }

    /// Closing or dropping the connection while a connect attempt's link
    /// waits to be adopted: the link is dropped on a background thread, which
    /// may wait for its I/O thread (here stuck in a NAS read), never on the
    /// calling thread. Closing is done once it is: that link has the folder.
    #[test]
    fn a_link_nobody_adopted_is_dropped_off_the_calling_thread() {
        for close in [false, true] {
            let (transport, release) = stuck_link(None, None);
            // The worker is done: its link waits in the channel.
            let (tx, rx) = mpsc::sync_channel(1);
            tx.send(Ok(Link {
                transport,
                access: Access::Write,
                has_updates: true,
                _releasing: Releasing(None),
            }))
            .ok()
            .unwrap();
            let mut c = bare("drop", quiet());
            c.phase = Phase::Connecting { rx };
            // If dropping waits for the stuck read, let it go after 2 s.
            let (done, wait_done) = mpsc::channel::<()>();
            let releaser = std::thread::spawn(move || {
                let _ = wait_done.recv_timeout(Duration::from_secs(2));
                drop(release);
            });
            let started = Instant::now();
            let mut closing = None;
            if close {
                closing = Some(c.close(&mut MemDocs::new()));
                let closing = closing.as_mut().unwrap();
                assert!(closing.try_result().is_none(), "the link is still there");
            } else {
                drop(c);
            }
            let took = started.elapsed();
            drop(done);
            releaser.join().unwrap();
            if let Some(closing) = &mut closing {
                let result = closing.wait(Duration::from_secs(20));
                assert!(matches!(result, Some(Ok(()))));
            }
            assert!(
                took < Duration::from_secs(1),
                "close={close}: the calling thread waited {took:?}"
            );
        }
    }

    /// The inner transport of a link with these notes from the start, and
    /// nothing to send or receive.
    struct Noted(LinkNotes);

    impl Transport for Noted {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(None)
        }

        fn notes(&self) -> LinkNotes {
            self.0.clone()
        }

        fn notes_seq(&self) -> u64 {
            1
        }
    }

    /// A new link (a reconnect) takes the old link's notes away, also when
    /// it has none of its own (its notes never change, so they are never
    /// copied): notes of each kind alone, a `not_compacted` hint too, are
    /// cleared and bump the generation.
    #[test]
    fn a_new_link_clears_the_old_links_notes() {
        let doc = DocKey::sublayer(&SublayerId::root());
        let cases = [
            LinkNotes {
                last_error: Some("unreadable".into()),
                ..LinkNotes::default()
            },
            LinkNotes {
                not_written: vec![(doc.clone(), NotWritten::Rewriting)],
                ..LinkNotes::default()
            },
            LinkNotes {
                not_compacted: vec![doc.clone()],
                ..LinkNotes::default()
            },
        ];
        let tick = Duration::from_millis(1);
        for notes in cases {
            assert!(!notes.is_empty(), "{notes:?}");
            let mut c = bare("renoted", quiet());
            let mut docs = MemDocs::new();
            // Notes are shown only for documents the set holds.
            edit(&mut docs, &doc, 1);
            linked(
                &mut c,
                ThreadedTransport::spawn(Noted(notes.clone()), tick, || {}),
            );
            wait_for("the old link's notes", || {
                c.pump(&mut docs);
                *c.link_notes() == notes
            });
            let generation = c.generation();
            let (tx, rx) = mpsc::sync_channel(1);
            tx.send(Ok(Link {
                transport: ThreadedTransport::spawn(Noted(LinkNotes::default()), tick, || {}),
                access: Access::Write,
                has_updates: true,
                _releasing: Releasing(None),
            }))
            .ok()
            .unwrap();
            c.phase = Phase::Connecting { rx };
            c.pump(&mut docs);
            assert!(matches!(c.phase, Phase::Linked { .. }), "adopted");
            assert_eq!(*c.link_notes(), LinkNotes::default(), "{notes:?}");
            assert!(c.generation() > generation, "{notes:?}");
        }
    }

    /// Stop sharing a folder and share it again at once while the old link
    /// is still letting go (its I/O stuck on the NAS for longer than
    /// [`CLIENT_ID_GRACE`] and the lock wait of [`DirTransport::open`]): the
    /// new connection waits for it instead of trying the lock, so no attempt
    /// fails, and our own lock is never reported as another session's.
    #[test]
    fn sharing_again_waits_until_our_old_link_let_go() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_owned();
        let client = ClientId::new("alice").unwrap();
        let folder = DirConfig {
            poll_interval: Duration::from_millis(20),
            watch: false,
            ..DirConfig::default()
        };
        // The old link holds the folder's lock; its I/O is stuck.
        let lock = DirTransport::open(&dir, client.clone(), folder.clone()).unwrap();
        let (transport, release) = stuck_link(None, Some(lock));
        let mut old = bare("alice", quiet());
        old.target = Target::Folder(dir.clone());
        linked(&mut old, transport);
        let started = Instant::now();
        drop(old);
        assert!(started.elapsed() < Duration::from_secs(1));

        let mut config = ConnectionConfig::new(client, quiet());
        config.folder = folder;
        config.backoff = Backoff {
            first: Duration::from_millis(100),
            jitter: 0.0,
            ..Backoff::default()
        };
        let mut new = Connection::start(Target::Folder(dir), config);
        let mut docs = MemDocs::new();
        // An attempt that tried the lock would go offline once the lock wait
        // ran out, and fail once the grace did: watch past both. The attempt
        // waits for the old link before it tries the lock, so it is still
        // connecting all along.
        let until = Instant::now() + CLIENT_ID_GRACE.max(LOCK_WAIT) + Duration::from_millis(1500);
        while Instant::now() < until {
            new.pump(&mut docs);
            let status = new.status();
            assert!(
                matches!(status.state, ConnectionState::Connecting),
                "{status:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(release);
        wait_for("online once the old link let go", || {
            new.pump(&mut docs);
            new.is_online()
        });
    }

    /// A folder with `updates/`, and a connection config that retries fast.
    fn folder_fixture(id: &str) -> (tempfile::TempDir, PathBuf, ConnectionConfig) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_owned();
        std::fs::create_dir_all(dir.join("updates")).unwrap();
        let mut config = ConnectionConfig::new(ClientId::new(id).unwrap(), quiet());
        config.folder = DirConfig {
            poll_interval: Duration::from_millis(20),
            watch: false,
            ..DirConfig::default()
        };
        config.backoff = Backoff {
            first: Duration::from_millis(50),
            jitter: 0.0,
            ..Backoff::default()
        };
        (tmp, dir, config)
    }

    /// Opening a folder we may write fails with access denied once (on
    /// Windows/SMB: our lock file is "delete pending" for longer than the
    /// lock wait, after another client's cleanup deleted it): a file of our
    /// own can be created in `updates/`, so it is not taken for a read-only
    /// folder; the attempt is retried and the link is writable. The probe
    /// leaves nothing behind: checked while the denied attempt is offline,
    /// since the retry that holds the lock removes our temporary files
    /// anyway (`DirTransport::remove_leftovers`).
    #[test]
    fn a_denied_lock_in_a_writable_folder_is_retried_not_read_only() {
        let (_tmp, dir, config) = folder_fixture("lock");
        fault::set(
            &dir,
            fault::Denied {
                open: 1,
                ..fault::Denied::default()
            },
        );
        let mut c = Connection::start(Target::Folder(dir.clone()), config);
        let mut docs = MemDocs::new();
        let mut offline = false;
        wait_for("online", || {
            c.pump(&mut docs);
            assert_ne!(c.access(), Access::Read, "{:?}", c.status());
            if matches!(c.status().state, ConnectionState::Offline { .. }) && !offline {
                offline = true;
                // The denied attempt probed before it reported; the retry
                // only starts on a later `pump`, once the backoff ran out.
                assert_eq!(c.connect_attempts(), 1);
                let left: Vec<_> = std::fs::read_dir(dir.join("updates"))
                    .unwrap()
                    .flatten()
                    .map(|e| e.file_name())
                    .filter(|n| n.to_string_lossy().contains(".tmp-"))
                    .collect();
                assert!(left.is_empty(), "the probe left {left:?}");
            }
            c.is_online()
        });
        assert!(offline, "the denied attempt went offline");
        assert_eq!(c.access(), Access::Write);
        assert_eq!(c.connect_attempts(), 2);
    }

    /// A folder linked read-only checks every `failed_retry` whether it can
    /// be written now; once it can, the connection connects again, writable,
    /// and the edit made meanwhile goes out.
    #[test]
    fn a_read_only_folder_link_becomes_writable_once_it_can_write() {
        let (_tmp, dir, mut config) = folder_fixture("upgrade");
        config.backoff.failed_retry = Some(Duration::from_millis(100));
        fault::set(
            &dir,
            fault::Denied {
                open: u32::MAX,
                probe: true,
                lock: false,
            },
        );
        let mut c = Connection::start(Target::Folder(dir.clone()), config);
        let mut docs = MemDocs::new();
        wait_for("online read-only", || {
            c.pump(&mut docs);
            c.is_online()
        });
        assert_eq!(c.access(), Access::Read);
        assert!(!c.session.config().send_data);
        let root = DocKey::sublayer(&SublayerId::root());
        edit(&mut docs, &root, 1);
        // Still not writable: checked a few times, the link stays.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(400) {
            c.pump(&mut docs);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.is_online());
        assert_eq!(c.access(), Access::Read);
        assert!(c.status().unsynced);
        assert_eq!(c.connect_attempts(), 1);
        // Writable now.
        fault::set(&dir, fault::Denied::default());
        wait_for("online writable, the edit written", || {
            c.pump(&mut docs);
            c.is_online() && c.access() == Access::Write && !c.status().unsynced
        });
        assert_eq!(c.connect_attempts(), 2);
        wait_for("the edit in our log", || {
            c.pump(&mut docs);
            dir.join("updates/root/upgrade.log").is_file()
        });
    }

    /// Our own lock file cannot be opened although `updates/` can be written
    /// (a lock file copied read-only or made by another user, a Windows
    /// folder marked read-only in Explorer): after [`LOCK_DENIED_ATTEMPTS`]
    /// offline attempts the folder is joined read-only instead of staying
    /// offline for good. The write check tries the lock file too, so the
    /// link stays as long as it cannot be opened (no reconnect and rescan
    /// every check), and becomes writable once it can.
    #[test]
    fn a_lock_file_denied_for_good_joins_read_only() {
        let (_tmp, dir, mut config) = folder_fixture("locked");
        config.backoff.failed_retry = Some(Duration::from_millis(100));
        fault::set(
            &dir,
            fault::Denied {
                open: u32::MAX,
                probe: false,
                lock: true,
            },
        );
        let mut c = Connection::start(Target::Folder(dir.clone()), config);
        let mut docs = MemDocs::new();
        let mut offline = 0;
        let mut was_offline = false;
        wait_for("online read-only", || {
            c.pump(&mut docs);
            let now_offline = matches!(c.status().state, ConnectionState::Offline { .. });
            offline += u32::from(now_offline && !was_offline);
            was_offline = now_offline;
            c.is_online()
        });
        assert_eq!(c.access(), Access::Read);
        assert_eq!(offline, LOCK_DENIED_ATTEMPTS);
        let attempts = u64::from(LOCK_DENIED_ATTEMPTS) + 1;
        assert_eq!(c.connect_attempts(), attempts);
        // Checked a few times, still denied: the link stays.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(400) {
            c.pump(&mut docs);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.is_online());
        assert_eq!(c.access(), Access::Read);
        assert_eq!(c.connect_attempts(), attempts);
        // The lock file can be opened again.
        fault::set(&dir, fault::Denied::default());
        wait_for("online writable", || {
            c.pump(&mut docs);
            c.is_online() && c.access() == Access::Write
        });
        assert_eq!(c.connect_attempts(), attempts + 1);
    }

    /// `n` pseudo-random letters (Loro does not get them much smaller).
    fn text(seed: u64, n: usize) -> String {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                char::from(b'a' + (x % 26) as u8)
            })
            .collect()
    }

    /// A link that lets at most `cap` bytes wait, like a hub link's
    /// `max_unsent`: a send that would make more wait fails, and so does
    /// every later one. `drain` bytes leave per `recv` (a peer that reads
    /// slowly). Records the documents of the data it took.
    struct Capped {
        hello: Option<Message>,
        unsent: usize,
        cap: usize,
        drain: usize,
        over: bool,
        took: Arc<Mutex<Vec<String>>>,
    }

    impl Transport for Capped {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            let len = msg.approx_len();
            if self.over || (self.unsent > 0 && self.unsent + len > self.cap) {
                self.over = true;
                return Err(SyncError::Hub(format!(
                    "{} bytes would wait, over {}",
                    self.unsent + len,
                    self.cap
                )));
            }
            self.unsent += len;
            if let Message::Updates { doc, .. } = msg {
                self.took.lock().unwrap().push(doc.to_string());
            }
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            self.unsent = self.unsent.saturating_sub(self.drain);
            Ok(self.hello.take())
        }

        fn backlog(&self) -> usize {
            self.unsent
        }
    }

    /// Closing while flow control holds back most of an upload (a first
    /// share of large sublayers over a slow link): the rest goes out on the
    /// closing thread with the session's flow control, as the link takes it,
    /// and everything arrives. It used to go out all at once, over the link's
    /// cap (a hub link's `max_unsent`): the link failed and closing reported
    /// an error although the peer kept reading.
    #[test]
    fn closing_sends_what_flow_control_held_back_as_the_link_takes_it() {
        let mut docs = MemDocs::new();
        let keys: Vec<DocKey> = (0..8)
            .map(|i| DocKey::parse(&format!("layer{i}")).unwrap())
            .collect();
        for (i, key) in keys.iter().enumerate() {
            let d = LoroDoc::new();
            d.get_map("m")
                .insert("v", text(i as u64 + 1, 4000))
                .unwrap();
            d.commit();
            docs.load(key.clone(), &d.export(ExportMode::Snapshot).unwrap())
                .unwrap();
        }
        // As the hub link's default is made (`HubLimits::max_unsent_for`):
        // two of the largest messages and `max_backlog`.
        let max_backlog = 1000;
        let largest = keys
            .iter()
            .map(|k| docs.export_updates(k, &Default::default()).unwrap().len() + 64)
            .max()
            .unwrap();
        let took = Arc::new(Mutex::new(Vec::new()));
        let link = Capped {
            hello: Some(Message::hello(ClientId::new("hub").unwrap(), Vec::new())),
            unsent: 0,
            cap: 2 * largest + max_backlog,
            drain: 500,
            over: false,
            took: took.clone(),
        };
        let mut c = bare("closing", quiet());
        c.session.config_mut().max_backlog = Some(max_backlog);
        linked(
            &mut c,
            ThreadedTransport::spawn(link, Duration::from_millis(1), || {}),
        );
        wait_for("online", || {
            c.pump(&mut docs);
            c.is_online()
        });
        assert!(c.session.stats().held_back > 0, "{:?}", c.session.stats());
        let mut closing = c.close(&mut docs);
        assert!(closing.unsynced().is_empty(), "{:?}", closing.unsynced());
        let result = closing
            .wait(Duration::from_secs(20))
            .map(|r| r.as_ref().map_err(ToString::to_string).copied());
        assert_eq!(result, Some(Ok(())));
        let mut got = took.lock().unwrap().clone();
        got.sort();
        got.dedup();
        let want: Vec<String> = keys.iter().map(ToString::to_string).collect();
        assert_eq!(got, want);
    }

    /// A link that says hello once and takes messages of at most `max`
    /// bytes, as a hub link does; records the documents of the data it took.
    struct Limited {
        hello: Option<Message>,
        max: usize,
        took: Arc<Mutex<Vec<String>>>,
    }

    impl Transport for Limited {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            crate::transport::check_size(&msg, Some(self.max))?;
            if let Message::Updates { doc, .. } | Message::Snapshot { doc, .. } = msg {
                self.took.lock().unwrap().push(doc.to_string());
            }
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(self.hello.take())
        }

        fn max_message_size(&self) -> Option<usize> {
            Some(self.max)
        }
    }

    /// A document whose changes do not fit in one message on the link is
    /// skipped and reported once; the link stays up, the document counts as
    /// unsynced, and `Closing::unsynced` lists it. Also when its edits wait
    /// for `close` (here: held back by `min_send_interval`): the closing
    /// thread's queue takes what the link takes, so the document is skipped
    /// there too. It used to be counted as sent and fail the closing
    /// thread's send: `close` reported an error and not the document.
    #[test]
    fn a_document_that_does_not_fit_stays_unsynced_and_closing_lists_it() {
        let mut docs = MemDocs::new();
        let load = |docs: &mut MemDocs, name: &str, len: usize| {
            let d = LoroDoc::new();
            d.get_map("m").insert("v", text(len as u64, len)).unwrap();
            d.commit();
            docs.load(
                DocKey::parse(name).unwrap(),
                &d.export(ExportMode::Snapshot).unwrap(),
            )
            .unwrap();
        };
        load(&mut docs, "a", 100);
        load(&mut docs, "b", 8000);
        let took = Arc::new(Mutex::new(Vec::new()));
        let link = Limited {
            hello: Some(Message::hello(ClientId::new("hub").unwrap(), Vec::new())),
            max: 4000,
            took: took.clone(),
        };
        let mut c = bare("too-large", quiet());
        linked(
            &mut c,
            ThreadedTransport::spawn(link, Duration::from_millis(1), || {}),
        );
        let mut errors = Vec::new();
        wait_for("a to be sent", || {
            let out = c.pump(&mut docs);
            errors.extend(out.errors);
            took.lock().unwrap().contains(&"a".to_owned())
        });
        for _ in 0..5 {
            errors.extend(c.pump(&mut docs).errors);
        }
        let key = |s: &str| DocKey::parse(s).unwrap();
        assert!(c.is_online());
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            matches!(&errors[0], SyncError::MessageTooLarge { doc: Some(d), max: 4000, .. } if *d == key("b")),
            "{errors:?}"
        );
        assert!(c.status().unsynced);
        assert_eq!(c.session().too_large(&docs), [key("b")]);

        c.session.config_mut().min_send_interval = Duration::from_secs(3600);
        edit(&mut docs, &key("a"), 1);
        load(&mut docs, "c", 8000);
        c.pump(&mut docs);
        let mut closing = c.close(&mut docs);
        assert_eq!(closing.unsynced(), [key("b"), key("c")]);
        let result = closing
            .wait(Duration::from_secs(20))
            .map(|r| r.as_ref().map_err(ToString::to_string).copied());
        assert_eq!(result, Some(Ok(())));
        assert_eq!(*took.lock().unwrap(), ["a", "a"]);
    }

    /// Our presence that does not fit in one message on the link (a very
    /// long selection) does not fail the link: the connection stays online,
    /// `presence_too_large` says the others do not see us, and the status
    /// generation changes when that starts and when a smaller one fits.
    #[test]
    fn a_presence_that_does_not_fit_keeps_the_link_and_is_shown() {
        let mut docs = MemDocs::new();
        let link = Limited {
            hello: Some(Message::hello(ClientId::new("hub").unwrap(), Vec::new())),
            max: 4000,
            took: Arc::new(Mutex::new(Vec::new())),
        };
        let mut c = bare("presence", quiet());
        linked(
            &mut c,
            ThreadedTransport::spawn(link, Duration::from_millis(1), || {}),
        );
        wait_for("online", || {
            c.pump(&mut docs);
            c.is_online()
        });
        assert!(!c.presence_too_large());
        let before = c.status().generation;
        let presence = |name: String| crate::PresenceState {
            name,
            ..crate::PresenceState::default()
        };
        c.set_presence(presence("n".repeat(5000)));
        let mut errors = Vec::new();
        wait_for("the presence to be refused", || {
            errors.extend(c.pump(&mut docs).errors);
            c.presence_too_large()
        });
        for _ in 0..5 {
            errors.extend(c.pump(&mut docs).errors);
        }
        assert!(c.is_online());
        assert!(
            matches!(
                &errors[..],
                [SyncError::MessageTooLarge {
                    doc: None,
                    max: 4000,
                    ..
                }]
            ),
            "{errors:?}"
        );
        let refused = c.status().generation;
        assert!(refused > before);
        c.set_presence(presence("short".to_owned()));
        wait_for("the smaller presence to go out", || {
            c.pump(&mut docs);
            !c.presence_too_large()
        });
        assert!(c.status().generation > refused);
        assert!(c.is_online());
    }

    /// A document the remote has more of than we do is listed by `behind`
    /// while online (not after the link failed). Nothing else shows it: the
    /// status is online and nothing is unsynced (e.g. a sublayer that does
    /// not fit in one message from the hub to us, which only the hub knows).
    #[test]
    fn documents_the_remote_has_more_of_are_listed_while_online() {
        let key = |s: &str| DocKey::parse(s).unwrap();
        let mut docs = MemDocs::new();
        edit(&mut docs, &key("a"), 1);
        edit(&mut docs, &key("b"), 1);
        // The hub has an edit of `a` we lack, and `b` as we have it.
        let theirs = LoroDoc::new();
        theirs
            .import(&docs.export_snapshot(&key("a")).unwrap())
            .unwrap();
        theirs.get_map("m").insert("w", 2).unwrap();
        theirs.commit();
        let versions = vec![
            (key("a"), theirs.oplog_vv()),
            (key("b"), docs.version(&key("b")).unwrap()),
        ];
        let link = Limited {
            hello: Some(Message::hello(ClientId::new("hub").unwrap(), versions)),
            max: 1 << 20,
            took: Arc::new(Mutex::new(Vec::new())),
        };
        let mut c = bare("behind", quiet());
        assert!(c.behind(&docs).is_empty());
        linked(
            &mut c,
            ThreadedTransport::spawn(link, Duration::from_millis(1), || {}),
        );
        wait_for("online", || {
            c.pump(&mut docs);
            c.is_online()
        });
        assert_eq!(c.behind(&docs), [key("a")]);
        assert!(!c.session().is_caught_up(&docs));
        let status = c.status();
        assert!(
            matches!(status.state, ConnectionState::Online { .. }) && !status.unsynced,
            "{status:?}"
        );
        // Offline, the session still answers for the old link; the
        // connection does not.
        c.lost(SyncError::Hub("gone".into()), Instant::now());
        assert!(!c.is_online());
        assert_eq!(c.session().behind(&docs), [key("a")]);
        assert!(c.behind(&docs).is_empty());
    }

    /// A connect attempt that hangs on the NAS (here: it waits for our old
    /// link to the folder to let go, whose I/O is stuck in a read) is
    /// reported as unresponsive after `unresponsive_after`, also to an app
    /// that pumps only when woken; pumps stay fast; the attempt goes on and
    /// links once the NAS answers.
    #[test]
    fn a_connect_that_hangs_on_the_nas_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_owned();
        let client = ClientId::new("hang").unwrap();
        let folder = DirConfig {
            poll_interval: Duration::from_millis(20),
            watch: false,
            ..DirConfig::default()
        };
        let lock = DirTransport::open(&dir, client.clone(), folder.clone()).unwrap();
        let (transport, release) = stuck_link(None, Some(lock));
        let mut old = bare("hang", quiet());
        old.target = Target::Folder(dir.clone());
        linked(&mut old, transport);
        drop(old);

        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let mut config = ConnectionConfig::new(
            client,
            Arc::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            }),
        );
        config.folder = folder;
        config.unresponsive_after = Duration::from_millis(300);
        let started = Instant::now();
        let mut c = Connection::start(Target::Folder(dir), config);
        let mut docs = MemDocs::new();
        c.pump(&mut docs);
        assert_eq!(c.status().state, ConnectionState::Connecting);
        let generation = c.generation();
        // Pumped only when woken: the alarm wakes us when it is due.
        wait_for("a wake", || woken.load(Ordering::SeqCst) > 0);
        let t = Instant::now();
        let out = c.pump(&mut docs);
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "{:?}",
            t.elapsed()
        );
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(out.status_changed);
        let state = c.status().state;
        assert!(
            matches!(state, ConnectionState::Unresponsive { since } if since >= started),
            "{state:?}"
        );
        // It stays so without new generations while the NAS hangs.
        let generation_unresponsive = c.generation();
        assert!(generation_unresponsive > generation);
        for _ in 0..20 {
            c.pump(&mut docs);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(c.generation(), generation_unresponsive);
        assert!(matches!(
            c.status().state,
            ConnectionState::Unresponsive { .. }
        ));
        assert_eq!(c.connect_attempts(), 1);
        // The NAS answers: online.
        drop(release);
        wait_for("online", || {
            c.pump(&mut docs);
            c.is_online()
        });
        assert_eq!(c.connect_attempts(), 1);
    }

    /// Edits handed to a link whose I/O thread is stuck (a NAS read that
    /// hangs) are not on their way: unsynced, although the session counts
    /// them as sent.
    #[test]
    fn edits_waiting_on_a_stuck_link_are_unsynced() {
        let hello = Message::hello(ClientId::new("folder").unwrap(), Vec::new());
        let (transport, release) = stuck_link(Some(hello), None);
        let mut c = bare("stuck", quiet());
        c.config.io_stall = Duration::from_millis(200);
        linked(&mut c, transport);
        let mut docs = MemDocs::new();
        wait_for("online", || {
            c.pump(&mut docs);
            c.is_online()
        });
        edit(&mut docs, &DocKey::sublayer(&SublayerId::root()), 1);
        c.pump(&mut docs);
        assert!(c.session.unsynced(&docs).is_empty(), "handed to the link");
        wait_for("unsynced", || {
            c.pump(&mut docs);
            c.status().unsynced
        });
        assert!(c.is_online());
        // Unstuck: the edit is on its way.
        drop(release);
        wait_for("synced", || {
            c.pump(&mut docs);
            !c.status().unsynced
        });
    }

    /// Hands out `first`; then never blocks, except for one `recv` that hangs
    /// (a NAS read) once `hang` is set, until `release` is sent to or
    /// dropped. `entered` hears when it hangs.
    struct Hangs {
        first: Option<Message>,
        hang: Arc<std::sync::atomic::AtomicBool>,
        entered: mpsc::Sender<()>,
        release: Receiver<()>,
    }

    impl Transport for Hangs {
        fn send(&mut self, _: Message) -> Result<(), SyncError> {
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            if let Some(m) = self.first.take() {
                return Ok(Some(m));
            }
            if self.hang.swap(false, Ordering::AcqRel) {
                let _ = self.entered.send(());
                let _ = self.release.recv();
            }
            Ok(None)
        }
    }

    /// An app that pumps only when woken sees a stuck link's edits as
    /// unsynced, and synced again right after the stall ended: the link's
    /// I/O thread wakes it then (nothing arrives, nothing waits to be
    /// written, no note changes). A link with no `min_send_interval` (a
    /// hub) used to show them unsynced until the next heartbeat (5 s). A
    /// folder link like this one was pumped every `min_send_interval` while
    /// unsynced; it no longer is for a stuck link (only for held-back
    /// edits), so without this wake-up it would wait for the heartbeat too.
    /// Nothing else wakes it here for an hour, so a
    /// wake-up that does not come fails at the deadline; that only bounds
    /// how long a busy machine may take to deliver one (it was 3 s, which a
    /// starved I/O or alarm thread can take). While the link stays stuck,
    /// the app is not woken over and over (an alarm armed for when the
    /// stall reached `io_stall`, already past, would wake it after every
    /// pump, see `schedule`), nor every `min_send_interval`.
    #[test]
    fn the_end_of_a_stall_wakes_the_app() {
        let (wake_tx, woken) = mpsc::channel::<()>();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = wake_tx.send(());
        });
        let mut c = bare("unstuck", wake.clone());
        c.config.io_stall = Duration::from_millis(200);
        // No other reason to wake for an hour (heartbeats, `Hello`s).
        let hour = Duration::from_secs(3600);
        c.session.config_mut().presence_heartbeat = hour;
        c.session.config_mut().hello_interval = None;
        let hang = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let inner = Hangs {
            first: Some(Message::hello(ClientId::new("folder").unwrap(), Vec::new())),
            hang: hang.clone(),
            entered: entered_tx,
            release: release_rx,
        };
        linked(
            &mut c,
            ThreadedTransport::spawn(inner, Duration::from_millis(1), move || wake()),
        );
        let root = DocKey::sublayer(&SublayerId::root());
        let mut docs = MemDocs::new();
        edit(&mut docs, &root, 1);
        wait_for("the first edit written", || {
            c.pump(&mut docs);
            c.is_online() && !c.status().unsynced
        });
        // The next read hangs; an edit of the same document waits for it.
        hang.store(true, Ordering::Release);
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the I/O thread got stuck");
        edit(&mut docs, &root, 2);
        while woken.try_recv().is_ok() {}
        c.pump(&mut docs);
        // From here on, pumped only when woken.
        let pump_when_woken =
            |c: &mut Connection,
             docs: &mut MemDocs,
             what: &str,
             done: &dyn Fn(&Connection, &MemDocs) -> bool| {
                let deadline = Instant::now() + Duration::from_secs(30);
                while !done(c, docs) {
                    let left = deadline.saturating_duration_since(Instant::now());
                    match woken.recv_timeout(left) {
                        Ok(()) => {
                            c.pump(docs);
                        }
                        Err(_) => panic!("not woken: {what}"),
                    }
                }
            };
        // Handed to the link (not held back), and shown unsynced.
        pump_when_woken(&mut c, &mut docs, "stuck", &|c, docs| {
            c.session.unsynced(docs).is_empty() && c.status().unsynced
        });
        assert!(!c.held_back, "a stuck link's edits are not held back");
        // While it stays stuck, nothing wakes the app over and over: the
        // stall alarm's time (`stall_start + io_stall`) has passed, and an
        // alarm armed for it would fire at once, after every pump. Nor
        // every `min_send_interval`: watched for 5 of those.
        let every = c.session.config().min_send_interval;
        assert_eq!(every, FOLDER_SEND_INTERVAL);
        let until = Instant::now() + 5 * every;
        let mut wakes = 0;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            if woken.recv_timeout(left).is_ok() {
                wakes += 1;
                c.pump(&mut docs);
            }
        }
        assert!(wakes <= 2, "woken {wakes} times while stuck");
        assert!(c.status().unsynced, "still stuck");
        drop(release);
        pump_when_woken(&mut c, &mut docs, "unstuck", &|c, _| !c.status().unsynced);
    }

    /// A stall that reaches `io_stall` after `pump` asked `stuck` (false),
    /// but before `schedule` arms the next alarm, still wakes the app at
    /// once, so the next pump shows the link as stuck (and its end wakes
    /// the app, see `the_end_of_a_stall_wakes_the_app`). `schedule` used to
    /// arm the stall alarm only while the stall was below `io_stall` as it
    /// measured it, later than the pump's start: then no alarm came until
    /// the next heartbeat (an hour here), and that test failed about a
    /// third of the time on a busy machine. Here `schedule` is called with
    /// a pump's start just before the stall reached `io_stall`, after it
    /// did.
    ///
    /// The stall is started by a message the test hands the link itself,
    /// so no pump sees it before that `schedule`, however long anything
    /// takes on a busy machine. It used to be started by the pump that
    /// handed an edit over, which then had to ask `stuck` within
    /// `io_stall` (200 ms) of handing it: a pump descheduled for that long
    /// saw the link stuck already, and the test failed. Nothing else can
    /// wake the app meanwhile: no `min_send_interval`, neither a heartbeat
    /// nor the "unresponsive" alarm armed while linking for an hour, and
    /// the link's I/O thread is stuck. So the wake-up is that `schedule`'s.
    #[test]
    fn a_stall_that_reaches_io_stall_during_a_pump_wakes_the_app() {
        let (wake_tx, woken) = mpsc::channel::<()>();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = wake_tx.send(());
        });
        let mut c = bare("crossing", wake.clone());
        let io_stall = Duration::from_millis(200);
        c.config.io_stall = io_stall;
        let hour = Duration::from_secs(3600);
        c.config.unresponsive_after = hour;
        c.session.config_mut().presence_heartbeat = hour;
        c.session.config_mut().hello_interval = None;
        // No alarm for edits held back.
        c.session.config_mut().min_send_interval = Duration::ZERO;
        let hang = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let inner = Hangs {
            first: Some(Message::hello(ClientId::new("folder").unwrap(), Vec::new())),
            hang: hang.clone(),
            entered: entered_tx,
            release: release_rx,
        };
        linked(
            &mut c,
            ThreadedTransport::spawn(inner, Duration::from_millis(1), move || wake()),
        );
        let root = DocKey::sublayer(&SublayerId::root());
        let mut docs = MemDocs::new();
        edit(&mut docs, &root, 1);
        wait_for("the first edit written", || {
            c.pump(&mut docs);
            c.is_online() && !c.status().unsynced
        });
        hang.store(true, Ordering::Release);
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the I/O thread got stuck");
        // A message waits for the stuck I/O thread; no pump runs until the
        // alarm below.
        let Phase::Linked { transport, .. } = &mut c.phase else {
            panic!("linked");
        };
        transport
            .send(Message::hello(
                ClientId::new("crossing").unwrap(),
                Vec::new(),
            ))
            .unwrap();
        let since = transport.stall_start().expect("a stall");
        // Until it reached `io_stall` (as long as that takes).
        let deadline = Instant::now() + Duration::from_secs(30);
        while transport.stalled() < io_stall {
            assert!(Instant::now() < deadline, "the stall did not last");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Wake-ups from before (the first edit's): none can come now.
        while woken.try_recv().is_ok() {}
        assert!(!c.unsynced, "no pump saw it stuck");
        c.schedule(since + io_stall - Duration::from_millis(1));
        woken
            .recv_timeout(Duration::from_secs(30))
            .expect("woken for the stall");
        c.pump(&mut docs);
        assert!(c.status().unsynced, "stuck");
        drop(release);
        let deadline = Instant::now() + Duration::from_secs(30);
        while c.status().unsynced {
            let left = deadline.saturating_duration_since(Instant::now());
            woken.recv_timeout(left).expect("woken once unstuck");
            c.pump(&mut docs);
        }
    }

    /// Says hello once and takes every message (`sent` hears of each); once
    /// `lose` is set, its next read reports `error` (the link is lost), with
    /// `reported` set right before, then nothing more.
    struct Losing {
        hello: Option<Message>,
        sent: mpsc::Sender<Message>,
        lose: Arc<std::sync::atomic::AtomicBool>,
        reported: Arc<std::sync::atomic::AtomicBool>,
        error: Option<SyncError>,
    }

    impl Transport for Losing {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            let _ = self.sent.send(msg);
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            if let Some(m) = self.hello.take() {
                return Ok(Some(m));
            }
            if self.lose.load(Ordering::Acquire)
                && let Some(e) = self.error.take()
            {
                self.reported.store(true, Ordering::Release);
                return Err(e);
            }
            Ok(None)
        }
    }

    /// The link's I/O thread reported the link lost (a hub that went away)
    /// but no pump took the report yet: closing still finds it, in its last
    /// pump, so an edit handed to the link that the remote never confirmed
    /// is listed as unsynced, and the result is that error. Whether the
    /// error ends the I/O thread (`Closed`) or not. Deterministic: the test
    /// closes on the I/O thread's first wake-up after its read returned the
    /// error, and the thread wakes the app only after it queued the error
    /// for `recv` (it is the only thread that calls `on_receive`). The hub
    /// test `edits_a_lost_link_did_not_confirm_stay_unsynced` closes before
    /// anything noticed the loss; it used to wait for any wake-up instead,
    /// which may come first from something else.
    #[test]
    fn close_lists_edits_a_lost_link_reported_before_any_pump_saw_it() {
        use std::sync::atomic::AtomicBool;
        let root = DocKey::sublayer(&SublayerId::root());
        for error in [SyncError::Closed, SyncError::Hub("connection reset".into())] {
            let lose = Arc::new(AtomicBool::new(false));
            let reported = Arc::new(AtomicBool::new(false));
            let (sent_tx, sent) = mpsc::channel();
            let inner = Losing {
                hello: Some(Message::hello(ClientId::new("hub").unwrap(), Vec::new())),
                sent: sent_tx,
                lose: lose.clone(),
                reported: reported.clone(),
                error: Some(error),
            };
            let (noticed_tx, noticed) = mpsc::channel();
            let on_receive = move || {
                if reported.load(Ordering::Acquire) {
                    let _ = noticed_tx.send(());
                }
            };
            let mut c = bare("losing", quiet());
            c.session.config_mut().hello_interval = None;
            c.session.config_mut().min_send_interval = Duration::ZERO;
            linked(
                &mut c,
                ThreadedTransport::spawn(inner, Duration::from_millis(1), on_receive),
            );
            let mut docs = MemDocs::new();
            edit(&mut docs, &root, 1);
            wait_for("the edit handed to the link", || {
                c.pump(&mut docs);
                c.is_online() && c.session.unsynced(&docs).is_empty()
            });
            // Handed over counts as synced while the link is up; the
            // remote's `Hello` confirmed nothing of it.
            assert!(!c.status().unsynced);
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match sent.recv_timeout(left).expect("the edit reached the link") {
                    Message::Updates { doc, .. } | Message::Snapshot { doc, .. } if doc == root => {
                        break;
                    }
                    _ => {}
                }
            }
            lose.store(true, Ordering::Release);
            noticed
                .recv_timeout(Duration::from_secs(20))
                .expect("the I/O thread reported the loss");
            // No pump since.
            let mut closing = c.close(&mut docs);
            assert_eq!(closing.unsynced(), std::slice::from_ref(&root));
            let result = closing
                .wait(Duration::from_secs(20))
                .map(|r| r.as_ref().map_err(ToString::to_string).copied());
            assert!(matches!(result, Some(Err(_))), "{result:?}");
        }
    }

    /// When one pump could not take everything that arrived, the next pump
    /// is requested from another thread, not by calling `wake` from inside
    /// `pump` (an agent's `wake` may take a lock the pumping thread holds).
    #[test]
    fn a_full_pump_wakes_from_another_thread() {
        let pumping = std::thread::current().id();
        let inline = Arc::new(AtomicUsize::new(0));
        let woken = Arc::new(AtomicUsize::new(0));
        let (i, w) = (inline.clone(), woken.clone());
        let mut c = bare(
            "full",
            Arc::new(move || {
                if std::thread::current().id() == pumping {
                    i.fetch_add(1, Ordering::SeqCst);
                } else {
                    w.fetch_add(1, Ordering::SeqCst);
                }
            }),
        );
        c.session.config_mut().max_messages_per_pump = 2;
        let (mut remote, near) = MemoryTransport::pair();
        linked(
            &mut c,
            ThreadedTransport::spawn(near, Duration::from_millis(1), || {}),
        );
        for _ in 0..500 {
            remote
                .send(Message::hello(ClientId::new("hub").unwrap(), Vec::new()))
                .unwrap();
        }
        let mut docs = MemDocs::new();
        let mut before = 0;
        wait_for("a pump that takes the maximum", || {
            before = woken.load(Ordering::SeqCst);
            let received = c.session.stats().messages_received;
            c.pump(&mut docs);
            c.session.stats().messages_received - received == 2
        });
        assert_eq!(inline.load(Ordering::SeqCst), 0, "woken from inside pump");
        wait_for("a wake", || woken.load(Ordering::SeqCst) > before);
    }

    /// Snapshot requests left for later pumps (`max_snapshots_per_pump`)
    /// bring the next pump soon, like a full pump: an app that pumps only
    /// when woken answers them all.
    #[test]
    fn snapshot_requests_left_for_later_wake_the_next_pump() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let mut c = bare(
            "snapshots",
            Arc::new(move || {
                w.fetch_add(1, Ordering::SeqCst);
            }),
        );
        // No other reason to wake for an hour: `Hello`s, heartbeats, a link
        // not online yet (`unresponsive_after`), sends that wait for the I/O
        // thread (`io_stall`; answering briefly stalls it). Any of these
        // would answer the rest on its own and hide a missing wake.
        let hour = Duration::from_secs(3600);
        c.config.unresponsive_after = hour;
        c.config.io_stall = hour;
        let config = c.session.config_mut();
        config.hello_interval = Some(hour);
        config.presence_heartbeat = hour;
        let (mut remote, near) = MemoryTransport::pair();
        linked(
            &mut c,
            ThreadedTransport::spawn(near, Duration::from_millis(1), || {}),
        );
        let mut docs = MemDocs::new();
        let names = ["a", "b", "c", "d", "e"];
        for doc in names {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m").insert("v", doc).unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(DocKey::parse(doc).unwrap(), &snapshot).unwrap();
        }
        remote
            .send(Message::hello(ClientId::new("folder").unwrap(), Vec::new()))
            .unwrap();
        for doc in names {
            remote
                .send(Message::SnapshotRequest {
                    doc: DocKey::parse(doc).unwrap(),
                })
                .unwrap();
        }
        // Wakes counted before each pump: the alarm may fire before the pump
        // returns.
        let mut before = 0;
        wait_for("the requests to arrive", || {
            before = woken.load(Ordering::SeqCst);
            c.pump(&mut docs);
            c.session.stats().messages_received >= 6
        });
        let mut answered = 0;
        let mut collect = |remote: &mut MemoryTransport| {
            while let Ok(Some(m)) = remote.recv() {
                answered += usize::from(matches!(m, Message::Snapshot { .. }));
            }
            answered
        };
        // Pump only when woken; each wake comes right away.
        let started = Instant::now();
        while c.session.pending_snapshot_requests() > 0 {
            wait_for("a wake", || woken.load(Ordering::SeqCst) > before);
            before = woken.load(Ordering::SeqCst);
            c.pump(&mut docs);
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "woken late: {:?}",
            started.elapsed()
        );
        wait_for("every answer", || collect(&mut remote) == names.len());
    }

    /// Snapshot requests still waiting when the connection closes are all
    /// answered, not only `max_snapshots_per_pump` of them: the link closes
    /// after this, and a shared folder whose write failed waits for its
    /// repair snapshot.
    #[test]
    fn close_answers_every_waiting_snapshot_request() {
        let mut c = bare("closing-snapshots", quiet());
        let (mut remote, near) = MemoryTransport::pair();
        let mut docs = MemDocs::new();
        let names = ["a", "b", "c", "d", "e"];
        for doc in names {
            let d = LoroDoc::new();
            d.get_map("m").insert("v", doc).unwrap();
            d.commit();
            docs.load(
                DocKey::parse(doc).unwrap(),
                &d.export(ExportMode::Snapshot).unwrap(),
            )
            .unwrap();
        }
        remote
            .send(Message::hello(ClientId::new("folder").unwrap(), Vec::new()))
            .unwrap();
        for doc in names {
            remote
                .send(Message::SnapshotRequest {
                    doc: DocKey::parse(doc).unwrap(),
                })
                .unwrap();
        }
        // The I/O thread takes in everything waiting before it says so, so
        // one pump receives all six messages.
        let (arrived_tx, arrived) = mpsc::channel();
        linked(
            &mut c,
            ThreadedTransport::spawn(near, Duration::from_millis(1), move || {
                let _ = arrived_tx.send(());
            }),
        );
        arrived
            .recv_timeout(Duration::from_secs(20))
            .expect("the requests arrived");
        c.pump(&mut docs);
        assert_eq!(c.session.stats().messages_received, 6);
        assert_eq!(c.session.pending_snapshot_requests(), 3);

        let mut closing = c.close(&mut docs);
        let result = closing
            .wait(Duration::from_secs(20))
            .map(|r| r.as_ref().map_err(ToString::to_string).copied());
        assert_eq!(result, Some(Ok(())));
        let mut answered = Vec::new();
        while let Ok(Some(m)) = remote.recv() {
            if let Message::Snapshot { doc, .. } = m {
                answered.push(doc.to_string());
            }
        }
        answered.sort();
        assert_eq!(answered, names);
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let b = Backoff::default();
        let d: Vec<u128> = (0..9).map(|n| b.delay(n).as_millis()).collect();
        assert_eq!(d, [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]);
        assert_eq!(b.delay(u32::MAX), b.max);
    }

    #[test]
    fn jitter_only_shortens_and_stays_in_range() {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut c = Connection::start(
            Target::Folder(PathBuf::from("/nonexistent/bae/connection/test")),
            ConnectionConfig::new(ClientId::new("jitter").unwrap(), wake),
        );
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            c.failures = 0;
            let d = c.next_delay();
            assert!(d <= Duration::from_millis(500), "{d:?}");
            assert!(d >= Duration::from_millis(375), "{d:?}");
            seen.insert(d);
        }
        assert!(seen.len() > 10, "jitter varies");
        c.config.backoff.jitter = 0.0;
        c.failures = 2;
        assert_eq!(c.next_delay(), Duration::from_secs(2));
        assert_eq!(c.failures, 3);
    }

    #[test]
    fn permanent_failures() {
        let refused = |status| SyncError::HubRefused {
            status,
            message: String::new(),
        };
        assert_eq!(classify(&refused(401)), Some(Failure::BadToken));
        assert_eq!(classify(&refused(403)), Some(Failure::NoAccess));
        assert_eq!(classify(&refused(404)), Some(Failure::NoSuchProject));
        assert_eq!(classify(&refused(400)), Some(Failure::Refused(400)));
        for transient in [429, 408, 500, 503] {
            assert_eq!(classify(&refused(transient)), None, "{transient}");
        }
        assert_eq!(
            classify(&SyncError::ClientIdInUse(ClientId::new("a").unwrap())),
            Some(Failure::ClientIdInUse)
        );
        assert_eq!(classify(&SyncError::Closed), None);
        assert_eq!(classify(&SyncError::Hub("reset".into())), None);
        // A `Hello` that does not fit: retrying does not help (#1056). A
        // document's data that does not fit is not a link error at all.
        assert_eq!(
            classify(&SyncError::MessageTooLarge {
                doc: None,
                size: 2 << 20,
                max: 1 << 20,
            }),
            Some(Failure::LimitTooSmall)
        );
        assert_eq!(
            classify(&SyncError::MessageTooLarge {
                doc: Some(DocKey::History),
                size: 2 << 20,
                max: 1 << 20,
            }),
            None
        );
    }

    #[test]
    fn access_parsing() {
        assert_eq!(Access::parse("read"), Access::Read);
        assert_eq!(Access::parse(" WRITE "), Access::Write);
        assert_eq!(Access::parse("admin"), Access::Unknown);
        assert!(Access::Unknown.can_write() && Access::Write.can_write());
        assert!(!Access::Read.can_write());
        for a in [Access::Read, Access::Write] {
            assert_eq!(Access::parse(a.as_str()), a);
        }
    }

    #[test]
    fn the_alarm_wakes_at_the_earliest_deadline() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let alarm = Alarm::spawn(Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }));
        let now = Instant::now();
        alarm.set(now + Duration::from_secs(3600));
        // Earlier wins; a later one while armed changes nothing.
        alarm.set(now + Duration::from_millis(20));
        alarm.set(now + Duration::from_secs(7200));
        let deadline = Instant::now() + Duration::from_secs(10);
        while woken.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the alarm never fired");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    /// One pump asks for a wake at once (more arrived than it took), then
    /// arms the next keep-alive. After the wake, the pump it leads to arms
    /// the keep-alive again: it must fire, not be taken as armed already.
    #[test]
    fn the_alarm_arms_again_after_an_earlier_wake() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let alarm = Alarm::spawn(Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }));
        for round in 1..=20 {
            let now = Instant::now();
            alarm.set(now);
            alarm.set(now + Duration::from_millis(30));
            wait_for("the wake at once", || {
                woken.load(Ordering::SeqCst) >= 2 * round - 1
            });
            // The pump after the wake.
            alarm.set(Instant::now() + Duration::from_millis(30));
            wait_for("the keep-alive", || {
                woken.load(Ordering::SeqCst) >= 2 * round
            });
        }
    }

    /// A pump with a stale clock asks for a wake at once just as the thread
    /// times out on the armed deadline (after the timeout, before the thread
    /// takes the lock), and the next pump arms a later deadline, which the
    /// thread merges into the one at once. The later one must still fire,
    /// not stay armed with nothing to fire it: every later `set` would be
    /// dropped as armed already.
    #[test]
    fn the_alarm_keeps_a_later_deadline_merged_into_an_earlier_one() {
        let woken = Arc::new(AtomicUsize::new(0));
        let (entered_tx, entered) = mpsc::channel::<()>();
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let w = woken.clone();
        let alarm = Alarm::spawn(Arc::new(move || {
            if w.fetch_add(1, Ordering::SeqCst) == 0 {
                let _ = entered_tx.send(());
                let _ = gate.lock().unwrap().recv();
            }
        }));
        let start = Instant::now();
        alarm.set(start + Duration::from_millis(20));
        {
            // The thread times out and waits for the lock; meanwhile a
            // `set(start)` (exactly what it does).
            let mut armed = lock_armed(&alarm.armed);
            std::thread::sleep(Duration::from_millis(100));
            alarm.tx.send(start).unwrap();
            *armed = Some(start);
        }
        // The thread let go of `armed` and wakes; the next pump arms later.
        entered.recv_timeout(Duration::from_secs(20)).unwrap();
        let later = Instant::now() + Duration::from_millis(50);
        alarm.set(later);
        release.send(()).unwrap();
        wait_for("the wake at once", || woken.load(Ordering::SeqCst) >= 2);
        std::thread::sleep(
            (later + Duration::from_millis(20)).saturating_duration_since(Instant::now()),
        );
        // Nothing stays armed: a new deadline (past the later one) fires.
        let before = woken.load(Ordering::SeqCst);
        alarm.set(Instant::now() + Duration::from_millis(1));
        wait_for("a new deadline", || woken.load(Ordering::SeqCst) > before);
    }

    #[test]
    fn the_token_is_not_printed() {
        let t = Target::Folder(PathBuf::from("x"));
        assert!(format!("{t:?}").contains('x'));
        #[cfg(feature = "hub")]
        {
            let t = Target::Hub {
                url: "ws://nas/projects/a".into(),
                token: Some("very-secret-token".into()),
            };
            assert!(!format!("{t:?}").contains("very-secret"));
            // The query parameter form (spec 3.1), also in a connection.
            for url in [
                "ws://nas/projects/a?token=very-secret-token",
                "ws://nas/projects/a?x=1&TOKEN=very-secret-token#top",
                "ws://nas/projects/a?token",
            ] {
                let t = Target::Hub {
                    url: url.into(),
                    token: None,
                };
                let shown = format!("{t:?}");
                assert!(!shown.contains("very-secret"), "{shown}");
                assert!(shown.contains("token=…"), "{shown}");
            }
            assert!(
                format!("{:?}", redact_token("ws://nas/projects/a?x=1&y=2#f"))
                    .contains("x=1&y=2#f")
            );
            let c = Connection::start(
                Target::Hub {
                    url: "ws://127.0.0.1:9/projects/a?token=very-secret-token&x=1".into(),
                    token: None,
                },
                ConnectionConfig::new(ClientId::new("u").unwrap(), quiet()),
            );
            let shown = format!("{c:?}");
            assert!(
                !shown.contains("very-secret") && shown.contains("x=1"),
                "{shown}"
            );
        }
    }

    #[cfg(feature = "hub")]
    #[test]
    fn an_unusable_url_fails_without_retrying() {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        for url in ["wss://nas/projects/a", "http://nas/projects/a", "not a url"] {
            let c = Connection::start(
                Target::Hub {
                    url: url.into(),
                    token: None,
                },
                ConnectionConfig::new(ClientId::new("u").unwrap(), wake.clone()),
            );
            assert_eq!(c.connect_attempts(), 0, "{url}");
            assert!(
                matches!(
                    c.status().state,
                    ConnectionState::Failed {
                        failure: Failure::BadTarget,
                        ..
                    }
                ),
                "{url}: {:?}",
                c.status()
            );
        }
    }

    /// A hub's connect attempt is bounded by its own timeouts: it counts as
    /// unresponsive only once it took longer than they allow (two
    /// `hub_timeout`s and [`HUB_CONNECT_SLACK`]), however short
    /// `unresponsive_after` is; a folder's at `unresponsive_after`. The same
    /// for a link that is up while the remote has not said hello.
    #[cfg(feature = "hub")]
    #[test]
    fn a_hub_attempt_is_unresponsive_only_past_its_own_timeouts() {
        let mut config = ConnectionConfig::new(ClientId::new("u").unwrap(), quiet());
        config.hub_timeout = Duration::from_millis(200);
        config.unresponsive_after = Duration::from_millis(50);
        let bound = Duration::from_millis(400) + HUB_CONNECT_SLACK;
        let mut c = Connection::start(
            Target::Hub {
                url: "ws://127.0.0.1:9/projects/a".into(),
                token: None,
            },
            config,
        );
        assert_eq!(c.unresponsive_after(), bound);
        // An attempt that never finishes.
        let (_worker, rx) = mpsc::sync_channel(1);
        c.phase = Phase::Connecting { rx };
        let mut docs = MemDocs::new();
        let ago = |d: Duration| Instant::now().checked_sub(d).unwrap();
        c.attempt_started = ago(Duration::from_millis(300));
        c.pump(&mut docs);
        assert_eq!(c.status().state, ConnectionState::Connecting);
        c.attempt_started = ago(bound + Duration::from_millis(100));
        c.pump(&mut docs);
        assert!(
            matches!(c.status().state, ConnectionState::Unresponsive { .. }),
            "{:?}",
            c.status()
        );
        // Linked, no `Hello` yet.
        let (_remote, near) = MemoryTransport::pair();
        linked(
            &mut c,
            ThreadedTransport::spawn(near, Duration::from_millis(1), || {}),
        );
        c.attempt_started = ago(Duration::from_millis(300));
        c.pump(&mut docs);
        assert_eq!(c.status().state, ConnectionState::Connecting);
        // A folder: at `unresponsive_after`.
        c.target = Target::Folder(PathBuf::from("/nonexistent/bae/connection/test"));
        assert_eq!(c.unresponsive_after(), Duration::from_millis(50));
        c.pump(&mut docs);
        assert!(
            matches!(c.status().state, ConnectionState::Unresponsive { .. }),
            "{:?}",
            c.status()
        );
    }

    /// Pressing Retry on an unusable URL does not start a retry loop.
    #[cfg(feature = "hub")]
    #[test]
    fn retry_does_not_connect_to_an_unusable_url() {
        let mut config = ConnectionConfig::new(ClientId::new("u").unwrap(), quiet());
        config.backoff.first = Duration::from_millis(10);
        let mut c = Connection::start(
            Target::Hub {
                url: "wss://nas/projects/a".into(),
                token: None,
            },
            config,
        );
        c.retry();
        let mut docs = MemDocs::new();
        for _ in 0..50 {
            c.pump(&mut docs);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(c.connect_attempts(), 0);
        assert!(
            matches!(
                c.status().state,
                ConnectionState::Failed {
                    failure: Failure::BadTarget,
                    ..
                }
            ),
            "{:?}",
            c.status()
        );
    }

    /// A remote too old for branches (protocol 1, a hub that was not
    /// upgraded) is never sent branch documents. A branch made while
    /// linked to one sets `branches_withheld` at once (the generation
    /// moves), and, never edited (a fork of main, which the remote has), the
    /// status stays synced. Edited, it is unsynced and closing lists it: the
    /// edits are only here. It is not held back either way: no pump sends
    /// it, so no alarm is armed for it every `min_send_interval` (300 ms on
    /// this folder-configured session). A new link withholds nothing before
    /// its remote's `Hello`, and one that knows branches is sent them.
    #[test]
    fn a_remote_too_old_for_branches_sets_branches_withheld_and_only_edits_stay_unsynced() {
        let root = DocKey::sublayer(&SublayerId::root());
        let branch =
            |id: &str| DocKey::branch(&crate::BranchId::parse(id).unwrap(), &SublayerId::root());
        let (untouched, edited) = (branch("untouched"), branch("edited"));
        let hello = |protocol| Message::Hello {
            protocol,
            client: ClientId::new("hub").unwrap(),
            versions: Vec::new(),
            seq: 1,
            ack: None,
        };
        // The documents `theirs` was sent data of since the last call.
        let data = |theirs: &mut MemoryTransport| {
            let mut got = Vec::new();
            while let Some(m) = theirs.recv().unwrap() {
                if let Message::Updates { doc, .. } | Message::Snapshot { doc, .. } = m {
                    got.push(doc);
                }
            }
            got
        };
        let mut docs = MemDocs::new();
        edit(&mut docs, &root, 1);
        let mut c = bare("old-hub", quiet());
        assert!(!c.session.config().min_send_interval.is_zero());
        let (ours, mut theirs) = MemoryTransport::pair();
        linked(
            &mut c,
            ThreadedTransport::spawn(ours, Duration::from_millis(1), || {}),
        );
        theirs.send(hello(1)).unwrap();
        let mut sent = Vec::new();
        // Synced once handed to the link; received once its I/O thread
        // sent it.
        wait_for("main synced and received", || {
            c.pump(&mut docs);
            sent.extend(data(&mut theirs));
            c.is_online() && !c.status().unsynced && sent.contains(&root)
        });
        assert!(!c.status().branches_withheld, "no branch yet");

        // A branch, never edited: a fork of main.
        let main = docs
            .get(&root)
            .unwrap()
            .export(ExportMode::Snapshot)
            .unwrap();
        docs.load(untouched.clone(), &main).unwrap();
        let generation = c.generation();
        c.pump(&mut docs);
        let status = c.status();
        assert!(status.branches_withheld);
        assert!(c.generation() > generation);
        assert!(!status.unsynced, "only main's ops, which the remote has");
        assert!(!c.held_back);
        let generation = c.generation();
        c.pump(&mut docs);
        assert_eq!(c.generation(), generation, "moves only when it changes");

        // Another branch, edited.
        docs.load(edited.clone(), &main).unwrap();
        edit(&mut docs, &edited, 2);
        c.pump(&mut docs);
        assert!(c.status().unsynced);
        assert_eq!(c.session.unsynced(&docs), std::slice::from_ref(&edited));
        assert!(!c.held_back, "no pump sends it");
        // Pumped past `min_send_interval`: still nothing of the branches.
        let until = Instant::now() + 2 * c.session.config().min_send_interval;
        while Instant::now() < until {
            c.pump(&mut docs);
            sent.extend(data(&mut theirs));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!sent.iter().any(DocKey::is_branch), "{sent:?}");
        assert!(c.status().unsynced && c.status().branches_withheld);

        // A new link (an upgraded hub): nothing withheld before its `Hello`.
        let (ours, mut theirs) = MemoryTransport::pair();
        linked(
            &mut c,
            ThreadedTransport::spawn(ours, Duration::from_millis(1), || {}),
        );
        let generation = c.generation();
        c.pump(&mut docs);
        assert!(!c.status().branches_withheld);
        assert!(c.generation() > generation);
        theirs.send(hello(crate::BRANCHES_SINCE)).unwrap();
        let mut sent = Vec::new();
        wait_for("the branches sent and received", || {
            c.pump(&mut docs);
            sent.extend(data(&mut theirs));
            c.is_online()
                && !c.status().unsynced
                && sent.contains(&untouched)
                && sent.contains(&edited)
        });
        assert!(!c.status().branches_withheld);
    }

    /// Closing while linked to a remote too old for branches lists the
    /// branch with edits (they are only here: the app warns before
    /// quitting), not the one never edited, and succeeds: nothing failed.
    #[test]
    fn closing_lists_only_edited_branches_a_remote_too_old_for_them_never_got() {
        let root = DocKey::sublayer(&SublayerId::root());
        let branch =
            |id: &str| DocKey::branch(&crate::BranchId::parse(id).unwrap(), &SublayerId::root());
        let (untouched, edited) = (branch("untouched"), branch("edited"));
        let mut docs = MemDocs::new();
        edit(&mut docs, &root, 1);
        let main = docs
            .get(&root)
            .unwrap()
            .export(ExportMode::Snapshot)
            .unwrap();
        docs.load(untouched.clone(), &main).unwrap();
        docs.load(edited.clone(), &main).unwrap();
        edit(&mut docs, &edited, 2);
        let mut c = bare("old-hub-close", quiet());
        let (ours, mut theirs) = MemoryTransport::pair();
        linked(
            &mut c,
            ThreadedTransport::spawn(ours, Duration::from_millis(1), || {}),
        );
        theirs
            .send(Message::Hello {
                protocol: 1,
                client: ClientId::new("hub").unwrap(),
                versions: Vec::new(),
                seq: 1,
                ack: None,
            })
            .unwrap();
        wait_for("main handed to the link", || {
            c.pump(&mut docs);
            while theirs.recv().unwrap().is_some() {}
            c.is_online() && !c.session.unsynced(&docs).contains(&root)
        });
        let mut closing = c.close(&mut docs);
        assert_eq!(closing.unsynced(), std::slice::from_ref(&edited));
        let result = closing
            .wait(Duration::from_secs(20))
            .map(|r| r.as_ref().map_err(ToString::to_string).copied());
        assert_eq!(result, Some(Ok(())));
    }

    /// Says hello once; then has `notes` (from the start); logs what reaches
    /// it, in order.
    struct NotedLog {
        hello: Option<Message>,
        notes: LinkNotes,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Transport for NotedLog {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            let what = match &msg {
                Message::Hello { .. } => "hello".to_owned(),
                m => format!("send {}", m.doc().map_or("", DocKey::as_str)),
            };
            self.log.lock().unwrap().push(what);
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(self.hello.take())
        }

        fn close(&mut self) -> Result<(), SyncError> {
            self.log.lock().unwrap().push("close".into());
            Ok(())
        }

        fn notes(&self) -> LinkNotes {
            self.notes.clone()
        }

        fn notes_seq(&self) -> u64 {
            1
        }

        fn set_held_docs(&mut self, docs: &BTreeSet<DocKey>) {
            let names: Vec<&str> = docs.iter().map(DocKey::as_str).collect();
            self.log
                .lock()
                .unwrap()
                .push(format!("held {}", names.join(",")));
        }
    }

    /// The link's notes about a document the `DocSet` does not hold (a
    /// deleted branch, a removed sublayer; here one not added yet) are not
    /// shown, nor do they make the status unsynced; its `last_error` is
    /// shown. Once the set holds the document they are shown (the
    /// generation moves) and its unwritten edits are unsynced; gone again,
    /// they are not, also offline, where the dead link's last notes stay.
    #[test]
    fn link_notes_list_only_documents_the_doc_set_holds() {
        let (a, b) = (DocKey::parse("a").unwrap(), DocKey::parse("b").unwrap());
        let notes = LinkNotes {
            last_error: Some("unreadable".into()),
            not_written: vec![(b.clone(), NotWritten::Rewriting)],
            not_compacted: vec![b.clone()],
            ..LinkNotes::default()
        };
        let only_error = LinkNotes {
            last_error: notes.last_error.clone(),
            ..LinkNotes::default()
        };
        let mut without_b = MemDocs::new();
        edit(&mut without_b, &a, 1);
        let mut with_b = MemDocs::new();
        edit(&mut with_b, &a, 1);
        edit(&mut with_b, &b, 2);
        let mut c = bare("held-notes", quiet());
        c.session.config_mut().min_send_interval = Duration::ZERO;
        let link = NotedLog {
            hello: Some(Message::hello(ClientId::new("folder").unwrap(), Vec::new())),
            notes: notes.clone(),
            log: Arc::new(Mutex::new(Vec::new())),
        };
        linked(
            &mut c,
            ThreadedTransport::spawn(link, Duration::from_millis(1), || {}),
        );
        wait_for("online with the link's notes", || {
            c.pump(&mut without_b);
            c.is_online() && c.link_notes().last_error.is_some() && !c.status().unsynced
        });
        assert_eq!(*c.link_notes(), only_error);

        let generation = c.generation();
        c.pump(&mut with_b);
        assert_eq!(*c.link_notes(), notes);
        assert!(c.generation() > generation);
        assert!(c.status().unsynced, "b's edits are not written");

        let generation = c.generation();
        c.pump(&mut without_b);
        assert_eq!(*c.link_notes(), only_error);
        assert!(c.generation() > generation);
        assert!(!c.status().unsynced);

        // Offline: the dead link's notes, filtered by each pump's set.
        c.phase = Phase::Offline {
            retry_at: Instant::now() + Duration::from_secs(3600),
            error: "gone".into(),
        };
        c.pump(&mut with_b);
        assert_eq!(*c.link_notes(), notes);
        c.pump(&mut without_b);
        assert_eq!(*c.link_notes(), only_error);
    }

    /// A shared folder whose link counts the updates of `a` it is handed: each
    /// was exported on the thread that pumps.
    struct CountedDir(DirTransport, Arc<AtomicUsize>);

    impl Transport for CountedDir {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            if matches!(&msg, Message::Updates { doc, .. } if doc.as_str() == "a") {
                self.1.fetch_add(1, Ordering::Relaxed);
            }
            self.0.send(msg)
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            self.0.recv()
        }

        fn notes(&self) -> LinkNotes {
            self.0.notes()
        }

        fn notes_seq(&self) -> u64 {
            self.0.notes_seq()
        }
    }

    /// An update larger than a record of a shared folder's log is exported
    /// once, not again on every new link (seconds at the real limit of 1 GiB,
    /// on the thread that owns the stage, #1056). The document stays unsynced
    /// and listed as too large, the others go out. Once somebody else's log
    /// has what did not fit, its later edits are written again.
    #[test]
    fn an_update_too_large_for_a_folder_is_not_exported_on_every_link() {
        const LIMIT: usize = 64 << 10;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("project.json"), "{}").unwrap();
        let (a, b) = (DocKey::parse("a").unwrap(), DocKey::parse("b").unwrap());
        let open = |id: &str, record_limit: usize| {
            let config = DirConfig {
                record_limit,
                poll_interval: Duration::from_millis(5),
                watch: false,
                ..DirConfig::default()
            };
            DirTransport::open(tmp.path(), ClientId::new(id).unwrap(), config).unwrap()
        };
        let exported = Arc::new(AtomicUsize::new(0));
        let mut c = bare("alice", quiet());
        c.session.config_mut().min_send_interval = Duration::ZERO;
        let mut docs = MemDocs::new();
        // Bytes that do not get smaller.
        let mut n = 1_u64;
        let large = (0..2 * LIMIT).map(|_| {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            char::from(b'0' + (n >> 58) as u8)
        });
        let large: String = large.collect();
        let made = LoroDoc::new();
        made.get_text("t").insert(0, &large).unwrap();
        made.commit();
        let all = made.export(ExportMode::Snapshot).unwrap();
        docs.import(&a, &all).unwrap();
        let link = |c: &mut Connection| {
            c.phase = Phase::Closed;
            let dir = CountedDir(open("alice", LIMIT), exported.clone());
            linked(
                c,
                ThreadedTransport::spawn(dir, Duration::from_millis(1), || {}),
            );
        };
        link(&mut c);
        wait_for("too large", || {
            c.pump(&mut docs);
            matches!(&c.link_notes().not_written[..], [(doc, NotWritten::TooLarge { .. })] if *doc == a)
        });
        assert_eq!(c.link_notes().updates_too_large, std::slice::from_ref(&a));
        assert_eq!(exported.load(Ordering::Relaxed), 1);
        for round in 0..3 {
            link(&mut c);
            edit(&mut docs, &b, round);
            wait_for("the other document", || {
                c.pump(&mut docs);
                c.is_online() && c.unsynced_docs(&docs) == [a.clone()]
            });
            assert_eq!(c.session.too_large(&docs), std::slice::from_ref(&a));
        }
        assert_eq!(exported.load(Ordering::Relaxed), 1, "exported again");

        // Another client with the same edits, whose log takes them.
        let mut bob = open("bob", 1 << 30);
        bob.send(Message::Updates {
            doc: a.clone(),
            version: docs.version(&a).unwrap(),
            data: all,
        })
        .unwrap();
        let doc = docs.get(&a).unwrap();
        doc.get_map("m").insert("later", 1).unwrap();
        doc.commit();
        wait_for("the later edit", || {
            c.pump(&mut docs);
            c.is_online() && c.unsynced_docs(&docs).is_empty()
        });
        assert_eq!(exported.load(Ordering::Relaxed), 2);
        assert!(c.session.too_large(&docs).is_empty());
    }

    /// Closing tells the link which documents the `DocSet` holds before the
    /// last pump sends anything, so before the link closes: a shared folder
    /// then fails the close only for unwritten edits of those
    /// (`DirTransport::close`). Pumps do not tell it.
    #[test]
    fn closing_tells_the_link_the_documents_it_holds_first() {
        let key = |s: &str| DocKey::parse(s).unwrap();
        let mut docs = MemDocs::new();
        edit(&mut docs, &key("a"), 1);
        let log = Arc::new(Mutex::new(Vec::new()));
        let link = NotedLog {
            hello: Some(Message::hello(ClientId::new("folder").unwrap(), Vec::new())),
            notes: LinkNotes::default(),
            log: log.clone(),
        };
        let mut c = bare("told", quiet());
        c.session.config_mut().hello_interval = None;
        linked(
            &mut c,
            ThreadedTransport::spawn(link, Duration::from_millis(1), || {}),
        );
        let sent = |what: &str| log.lock().unwrap().iter().any(|l| l == what);
        wait_for("a sent", || {
            c.pump(&mut docs);
            sent("send a")
        });
        // Not pumped: only the close sends it.
        edit(&mut docs, &key("b"), 2);
        let mut closing = c.close(&mut docs);
        let result = closing
            .wait(Duration::from_secs(20))
            .map(|r| r.as_ref().map_err(ToString::to_string).copied());
        assert_eq!(result, Some(Ok(())));
        let log = log.lock().unwrap().clone();
        let held: Vec<usize> = (log.iter().enumerate())
            .filter(|(_, l)| l.starts_with("held"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(held.len(), 1, "only the close: {log:?}");
        assert_eq!(log[held[0]], "held a,b", "{log:?}");
        let at = |what: &str| log.iter().position(|l| l == what).unwrap();
        assert!(held[0] < at("send b"), "{log:?}");
        assert_eq!(log.last().map(String::as_str), Some("close"), "{log:?}");
    }
}

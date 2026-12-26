//! Shared-folder transport (`docs/spec/sync.md` §4): no server, the project
//! directory on a NAS share is the remote.
//!
//! Every client appends only to its own `updates/<doc>/<client-id>.log` and reads
//! everyone else's. Logs are sequences of checksummed records; the first record is
//! a JSON header, the rest are encoded [`Message::Updates`] / [`Message::Snapshot`].
//! A client compacts only its own log (rewrite as one snapshot, then rename), so
//! concurrent compactions never interfere.
//!
//! Logs of clients that left are deleted once another log holds everything in
//! them (§4.7, [`DirTransport`]'s cleanup section below).

use bae_model::ColdSort as _;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[cfg(not(feature = "test-nas"))]
use std::fs::{self, File, OpenOptions};
#[cfg(feature = "test-nas")]
mod test_fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
#[cfg(feature = "test-nas")]
pub use test_fs::test_file_operations;
#[cfg(feature = "test-nas")]
use test_fs::{self as fs, File, OpenOptions};

use bae_model::loro::{EncodedBlobMode, LoroDoc, VersionVector};
use bae_model::project::SavingLock;
use serde::{Deserialize, Serialize};

use crate::client::ClientId;
use crate::error::SyncError;
use crate::protocol::{DocKey, Message};
use crate::transport::{LinkNotes, NotWritten, Transport};

pub(crate) mod live;
mod read;
mod single;

pub use read::{LogsRead, read_logs};
pub(crate) use single::file_error;
use single::{FileBase, Place, place};
pub use single::{Folded, Kept, discard, document_of, fold, fold_with, is_open};

/// `format` of a log header.
pub const LOG_FORMAT: &str = "bae.sync.log";
/// Log format version written by this build.
pub const LOG_VERSION: u32 = 1;

const UPDATES: &str = "updates";
/// What a project folder has from its first save on.
const MANIFEST: &str = "project.json";
const PRESENCE: &str = "presence";
const PRESENCE_EXT: &str = "presence";
/// Presence files untouched this long (on the file server's clock) are deleted
/// by anyone (crashed clients).
const PRESENCE_GC: Duration = Duration::from_secs(24 * 3600);
/// Between scans of the folder while we drag something. (Those who have the
/// project open are followed without them.)
const WHILE_DRAGGING: Duration = Duration::from_secs(10);
/// Whoever wrote no heartbeat for this long does not have the project open.
const GONE_AFTER: Duration = Duration::from_secs(60);
/// Logs started before anything is written to them, at most.
const STARTED_LOGS: usize = 4;
/// How long a reading of the file server's clock is reused (plus the time
/// since) before the probe file is written again.
const SERVER_CLOCK_REUSE: Duration = Duration::from_secs(60);
const SUBLAYERS: &str = "sublayers";
const LOG_EXT: &str = "log";
const LOCK_EXT: &str = "lock";
/// Temporary files are named `<client>.tmp-<random>` (client IDs have no dots).
const TMP_MARK: &str = ".tmp-";
const SNAPSHOT_EXT: &str = "loro";
/// A cleanup pass holds a departed client's lock for a moment while it deletes
/// one of that client's files (a few round trips to the file server, which may
/// be far away over a VPN), so `open` retries a held lock for this long before
/// it reports [`SyncError::ClientIdInUse`].
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_RETRY: Duration = Duration::from_millis(50);
/// `len: u32` + 8 checksum bytes.
const RECORD_HEADER: usize = 12;
/// Larger lengths mean a corrupt record (readers). Writers keep every record
/// within this too (`DirConfig::record_limit`).
const MAX_RECORD: usize = 1 << 30;
const MAX_HEADER: usize = 64 * 1024;
const MAX_DEPTH: usize = 16;
/// The cleanup reads a log at most this much at a time (§4.7): a poll that
/// reads a large log on a slow share stops after this and goes on at the next.
const SUMMARY_CHUNK: u64 = 8 << 20;
/// `client` of the `Hello`s the folder sends.
const FOLDER_CLIENT: &str = "shared-folder";

/// Settings of a [`DirTransport`].
#[derive(Clone, Debug)]
pub struct DirConfig {
    /// Desktop connections: follow active logs and publish ephemeral
    /// presence separately from the durable writer.
    pub live: bool,
    /// How often to look for changes. File-system notifications (feature `watch`)
    /// only make polls happen sooner; they are unreliable on SMB.
    pub poll_interval: Duration,
    /// Own logs smaller than this are never compacted.
    pub compact_min_bytes: u64,
    /// Compact when the own log is this many times larger than right after the
    /// last compaction.
    pub compact_ratio: u64,
    /// Every this many polls, re-open every log even if its size and modification
    /// time look unchanged (coarse timestamps, stale SMB attribute caches).
    pub full_check_every: u32,
    /// Watch the folder for changes (needs the `watch` feature; ignored without).
    pub watch: bool,
    /// Clients that showed no sign of life for this long (no write to any of their
    /// logs, no presence heartbeat, lock not held) count as departed: their logs
    /// are deleted once another log holds everything in them (§4.7). Temporary
    /// files this old are leftovers of crashed writers and are deleted too.
    /// `None` (the default): never delete anything. Turn it on explicitly, with
    /// [`DirConfig::RECOMMENDED_INACTIVE_AFTER`]: the hub does for its own
    /// project directories; the app should once the cleanup has been tried on
    /// real NAS shares (spec 4.8: how their file locks behave).
    pub inactive_after: Option<Duration>,
    /// How often to look for departed clients' files. The first pass runs this
    /// long after the first scan.
    pub cleanup_interval: Duration,
    /// When a departed client's log is not held by any other log, ask our session
    /// for a snapshot of that document (again only after the folder changed) so
    /// our own log holds it and a later pass can delete it.
    pub absorb_departed: bool,
    /// At most this many documents are taken over (`absorb_departed`) per pass:
    /// each answer is a whole snapshot exported on the thread that owns the
    /// stage (the session answers only `SessionConfig::max_snapshots_per_pump`
    /// per pump, but a pass asking for dozens would keep it busy for many).
    /// The others are taken over in later passes.
    pub absorb_per_pass: usize,
    /// About how long one poll may spend on a cleanup pass. The cleanup runs
    /// inside `recv` (on the transport's thread), and a first pass reads every
    /// log of a document a departed client wrote to from its start; on a slow
    /// share that would hold up reading and writing for long. A pass that needs
    /// more goes on at the next poll where it stopped (what it read is kept in
    /// its summaries). Checked between logs and between chunks of 8 MiB of one
    /// log; every poll reads at least one, so a pass always ends.
    ///
    /// Not a hard bound: what is checked is only the reading of logs. Each
    /// poll that does cleanup work reads at least one chunk (up to 8 MiB, a
    /// larger record whole) before it looks at the clock, and the start of a
    /// pass (listing `updates/` and `presence/`, a `stat` per file, removing
    /// stale temporary files, the server-clock probe) and its end (the lock
    /// files of departed clients) are not timed at all. All of it runs on the
    /// transport's own thread (a `ThreadedTransport`'s in the app and the
    /// hub), never on the UI thread, but on a slow SMB share one poll can
    /// still take a second or two.
    pub cleanup_budget: Duration,
    /// The largest record payload written, in bytes (`Message::encoded_len`
    /// of what is written); more than 1 GiB, what readers take, counts as
    /// 1 GiB, the default. A message over it is not written (spec 4.3): an
    /// update makes the log be rewritten from a snapshot instead (one
    /// holding only ops our log has already is dropped: nothing is
    /// missing), a snapshot over it is reported ([`LinkNotes`]), a presence
    /// over it is skipped. Only for tests, which lower it.
    #[doc(hidden)]
    pub record_limit: usize,
    /// This client was linked to the folder before (a reconnect, set by
    /// [`crate::Connection`]): [`DirTransport::open`] and
    /// [`DirTransport::open_read_only`] then require `updates/` to be there
    /// already instead of creating it, and a read-only link checks it on
    /// every poll like a writable one. Without it, a folder that went away
    /// and left an empty directory in its place (the mount point of a NAS
    /// share unmounted on Linux) would be joined as a new, empty project
    /// folder: online, synced, every edit written only to the local disk
    /// (spec 4.4, 7.4). `false` (the default): the first join, which creates
    /// `updates/` and `presence/` in an existing project directory.
    pub rejoin: bool,
    /// With [`rejoin`](Self::rejoin): nobody may have shared the folder yet.
    /// [`DirTransport::open`] makes `updates/` if the project itself is there
    /// (its `project.json`), so an empty directory in its place is still not
    /// taken for it (spec 7.4). [`crate::Connection`] does this until its first
    /// link.
    pub first: bool,
    /// When the app was last busy ([`Activity`]: input, playback). With it, a
    /// snapshot to compact our log of a document, or to take a departed
    /// client's log over (both can wait), is asked of the session only once
    /// the app was quiet for `quiet_before_export`, or `max_export_delay`
    /// after it was first wanted, when our log of it (or the departed one)
    /// is over `defer_exports_over` bytes: the session exports a whole
    /// snapshot on the thread that owns the stage, the app's UI thread, and
    /// a large one takes long enough to stall a drag (#1110). A repair's
    /// snapshot is asked for at once. `None` (the default; the hub): every
    /// request at once.
    pub activity: Option<Activity>,
    pub defer_exports_over: u64,
    pub quiet_before_export: Duration,
    pub max_export_delay: Duration,
}

/// When the app was last busy (input, playback), shared with its shared
/// folder links ([`DirConfig::activity`]). Clones share it.
#[derive(Clone, Debug, Default)]
pub struct Activity(Arc<Mutex<ActivityState>>);

#[derive(Debug, Default)]
struct ActivityState {
    /// When the app was last busy.
    busy_at: Option<Instant>,
    /// The time to go by instead of the system clock's: tests set it and
    /// move it on, so waits are decided by the order of their steps, not by
    /// how fast the machine runs them.
    #[cfg(test)]
    clock: Option<Instant>,
}

impl ActivityState {
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(t) = self.clock {
            return t;
        }
        Instant::now()
    }
}

impl Activity {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, ActivityState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The app is busy now.
    pub fn touch(&self) {
        let mut state = self.state();
        state.busy_at = Some(state.now());
    }

    /// How long the app has been quiet at `now`: for ever if it never was
    /// busy.
    pub fn quiet_for(&self, now: Instant) -> Duration {
        self.state()
            .busy_at
            .map_or(Duration::MAX, |t| now.saturating_duration_since(t))
    }

    /// The time the waits for quiet go by ([`DirConfig::activity`]): the
    /// system clock's.
    fn now(&self) -> Instant {
        self.state().now()
    }

    /// Stop the clock at `t` ([`Activity::now`]); [`Activity::advance`]
    /// moves it on.
    #[cfg(test)]
    fn set_clock(&self, t: Instant) {
        self.state().clock = Some(t);
    }

    #[cfg(test)]
    fn advance(&self, by: Duration) {
        let mut state = self.state();
        let now = state.now();
        state.clock = Some(now + by);
    }
}

impl DirConfig {
    /// The `inactive_after` to use when turning the cleanup on: three days.
    pub const RECOMMENDED_INACTIVE_AFTER: Duration = Duration::from_secs(3 * 24 * 3600);
}

impl Default for DirConfig {
    fn default() -> Self {
        DirConfig {
            live: false,
            poll_interval: Duration::from_secs(1),
            compact_min_bytes: 1 << 20,
            compact_ratio: 4,
            full_check_every: 30,
            watch: true,
            inactive_after: None,
            cleanup_interval: Duration::from_secs(10 * 60),
            absorb_departed: true,
            absorb_per_pass: 1,
            cleanup_budget: Duration::from_millis(50),
            record_limit: MAX_RECORD,
            rejoin: false,
            first: false,
            activity: None,
            defer_exports_over: 16 << 20,
            quiet_before_export: Duration::from_secs(2),
            max_export_delay: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct LogHeader {
    format: String,
    version: u32,
    doc: String,
    client: String,
    generation: String,
}

/// Snapshot requests for a document whose own log fell behind. Later ones (the
/// request was lost, or the rewrite failed too) wait, because the session
/// exports a whole snapshot for each on the thread that owns the stage, and a
/// folder that is down may stay down for a while. When the first goes out and
/// how long later ones wait depends on why the log fell behind: see
/// [`Repair`].
#[derive(Debug)]
struct Behind {
    /// When the next request goes out ([`DirTransport::rerequest_behind`]).
    next_request: Instant,
    /// How long the next request waits once one goes out; doubled as each
    /// goes out, up to `BEHIND_MAX_DELAY`. A failed rewrite has the next
    /// request wait at least this long from the failure.
    delay: Duration,
}

/// Longest wait between two snapshot requests for a log that fell behind.
const BEHIND_MAX_DELAY: Duration = Duration::from_secs(60);

/// When a log that fell behind asks our session for the snapshot to rewrite
/// it with ([`DirTransport::fell_behind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repair {
    /// At once. With no answer, again the poll interval (at least 100 ms)
    /// later, then 2, 4, 8, ... times the poll interval after the first
    /// request; when each answer comes and its rewrite fails too, the poll
    /// interval after the first failure, then twice, four times that, ...
    /// after each. At most `BEHIND_MAX_DELAY` apart. After a failed write,
    /// or a log deleted or replaced underneath us.
    Soon,
    /// At once, then again only every `BEHIND_MAX_DELAY`: the snapshot is
    /// larger than a log record, or likely to be. The log fell behind
    /// because of a snapshot larger than a record that held edits in no
    /// file, or its snapshot to compact with did not fit (`unsplittable`).
    /// The session exports it on the thread that owns the stage, which
    /// takes seconds at the real limit (1 GiB): the first answer is usually
    /// still being exported when the poll interval has passed, and the
    /// answer to every request asked again before it came would be another
    /// such export, thrown away (it does not fit either, or the first one
    /// already rewrote the log). An update larger than a record asks for
    /// no repair at all ([`DirTransport::oversized`]).
    Large,
}

#[derive(Debug)]
struct OwnLog {
    path: PathBuf,
    generation: String,
    /// Bytes written (and verified) so far.
    len: u64,
    /// Size right after the last compaction.
    compacted_len: u64,
    /// Our length when we asked our session for a snapshot to compact with, until
    /// one arrives. Asked again once the log doubled since: the answer may have
    /// been lost (a session that failed or went away), and one lost answer must
    /// not stop compaction for the rest of the session. Moved to our length
    /// after the first update written since we asked for a snapshot
    /// (`DirTransport::awaited`), also one asked for to take over another
    /// client's log: the edits the session sends right before its answer.
    snapshot_requested: Option<u64>,
    /// Union of the versions of the records in this generation of the log, ours
    /// and those adopted from an earlier session: an upper bound of its ops. A
    /// snapshot replaces the log only if its version includes this.
    vmax: VersionVector,
    /// Holds records this build cannot read (a newer version's message types):
    /// `vmax` may not bound them, so the log is never replaced, only appended
    /// to. Every requested snapshot is appended, and the next is asked for
    /// once the log grew `compact_ratio`-fold since (only after a downgrade:
    /// a newer build wrote those records as this client).
    foreign: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceKind {
    /// Another client's log.
    Log,
    /// `sublayers/<doc>.loro` (written by `Project::save`), a branch's
    /// `branches/<branch>/<sublayer>.loro` or `history.loro`.
    Base,
}

#[derive(Debug)]
struct Source {
    doc: DocKey,
    kind: SourceKind,
    generation: Option<String>,
    /// Logs: read position (a record boundary).
    offset: u64,
    /// `(len, mtime)` when last read.
    seen: Option<(u64, Option<SystemTime>)>,
}

/// Size, records and problems of one shared folder, for diagnostics and tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirStats {
    pub polls: u64,
    pub records_read: u64,
    pub records_written: u64,
    pub compactions: u64,
    /// Own logs that had to be rewritten because they were changed underneath us.
    pub repairs: u64,
    /// Snapshots from our session that did not hold everything in our own log
    /// (records it had not imported), so they were appended to the log instead
    /// of replacing it.
    pub snapshots_appended: u64,
    /// Cleanup passes started (§4.7).
    pub cleanups: u64,
    /// Polls that worked on a cleanup pass: more than `cleanups` when passes
    /// were split (`DirConfig::cleanup_budget`).
    pub cleanup_slices: u64,
    /// Reads of logs for the cleanup: each reads from where the last read of
    /// that log stopped, at most 8 MiB.
    pub cleanup_reads: u64,
    /// Departed clients' logs deleted because another log holds all of them.
    pub logs_removed: u64,
    /// Leftover temporary files of crashed writers and lock files of departed
    /// clients deleted.
    pub stale_files_removed: u64,
    /// Snapshots asked of our session so our own log takes over a departed
    /// client's log.
    pub absorb_requests: u64,
    /// Compaction and takeover snapshots that waited for the app to be quiet
    /// ([`DirConfig::activity`]).
    pub exports_deferred: u64,
    /// Updates from our session larger than a log record
    /// (`DirConfig::record_limit`) that made the document `too_large`
    /// (spec 4.3); none of them is written. Not
    /// counted: those holding only ops our log has already (dropped,
    /// nothing is missing), and those of a document whose log is already
    /// behind or too large (not written either way).
    pub oversized_updates: u64,
}

/// What a log holds, as far as the cleanup is concerned (§4.7).
#[derive(Clone, Debug)]
struct LogSummary {
    /// `(len, mtime)` of the bytes summarized.
    stamp: (u64, Option<SystemTime>),
    /// `generation` of its header; `None` if the header is unreadable or not of
    /// this document.
    generation: Option<String>,
    /// End of the last intact record. A later read of the same generation goes
    /// on from here: its owner only ever appends to it.
    end: u64,
    /// Records after the header so far.
    records: u64,
    /// The log is self-contained up to this version: its first record is a full
    /// (not shallow) snapshot holding exactly these ops. Later records are deltas
    /// against what the folder had and may rely on ops in other logs, so they
    /// add nothing here.
    base: Option<VersionVector>,
    /// Upper bound of the ops in the log: the union of its records' versions
    /// (each is the writer's whole version at export time) and of the end
    /// versions the Loro blobs themselves declare.
    vmax: VersionVector,
    /// Every intact record so far is one we understand: `Updates` / `Snapshot`
    /// of this document whose Loro blobs decode.
    understood: bool,
    /// ... and nothing follows the last of them (no torn or corrupt tail). Only
    /// then is `vmax` known to bound everything in the log.
    complete: bool,
    /// Only part of the bytes at `stamp` were read (`SUMMARY_CHUNK`): not
    /// `complete`, and the next read goes on from `end`. Never set when what
    /// stopped the read is a corrupt record or an unusable header: that is
    /// final.
    partial: bool,
}

/// A cleanup pass (§4.7) under way: what its start listed, and the documents
/// still to do. A pass may take several polls (`DirConfig::cleanup_budget`).
/// What it decides from the listing is checked again right before anything is
/// deleted (the log, the owner's presence file and lock, the container), so a
/// listing a few polls old only widens the moment the owner could come back
/// in, which those checks cover as before.
#[derive(Debug)]
struct CleanupPass {
    /// "Now" on the file server's clock at the start (`server_now`). Later
    /// slices use it too: files only look younger.
    now: SystemTime,
    after: Duration,
    /// Our `owner_key`.
    us: String,
    /// Documents with logs of departed clients still to do: their logs
    /// (owner, path).
    docs: VecDeque<(DocKey, Vec<(String, PathBuf)>)>,
    /// Lock files in `updates/` (owner, path), done last.
    locks: Vec<(String, PathBuf)>,
    /// How long each client (`owner_key`) has been idle.
    idle: BTreeMap<String, Duration>,
    /// Logs each client still has.
    left: BTreeMap<String, usize>,
    /// Documents taken over so far (`DirConfig::absorb_per_pass`).
    absorbed: usize,
}

impl CleanupPass {
    /// Whether `owner` counts as departed (rule 1, by the listing).
    fn gone(&self, owner: &str) -> bool {
        let key = owner_key(owner);
        key != self.us
            && ClientId::new(owner).is_ok()
            && self.idle.get(&key).is_none_or(|&age| age > self.after)
    }
}

/// How much one poll may still do of a cleanup pass.
#[derive(Debug)]
struct Budget {
    /// `None`: no limit.
    deadline: Option<Instant>,
    /// Something was read or done: from now on the deadline counts (so every
    /// poll gets something done).
    worked: bool,
}

impl Budget {
    fn new(time: Duration) -> Self {
        Budget {
            deadline: Instant::now().checked_add(time),
            worked: false,
        }
    }

    fn spent(&self) -> bool {
        self.worked && self.deadline.is_some_and(|d| Instant::now() >= d)
    }
}

/// Whether a cleanup may run while holding a departed client's lock.
enum OwnerLock {
    /// We hold it (shared): the owner cannot be running, nor start until we
    /// drop this.
    Held(File),
    /// Held by someone: the owner is running.
    Busy,
    /// No lock file, or no locking on this file system: decide by time alone.
    Unknown,
}

/// The shared-folder [`Transport`]. Its I/O is synchronous and may be slow on a
/// NAS: run it on a background thread with [`crate::ThreadedTransport`].
pub struct DirTransport {
    /// Documents to start a log of once nothing else is to do
    /// ([`start_log`](Self::start_log)).
    to_start: Vec<DocKey>,
    live: Option<live::Live>,
    /// The folder with `updates/` and `presence/`: the project's own folder,
    /// or the team folder of one that is a single file.
    root: PathBuf,
    /// The project's file, if it is one.
    file: Option<FileBase>,
    /// What the logs of the others claim to hold, by document: compared with
    /// what the project's file has.
    others: BTreeMap<DocKey, VersionVector>,
    client: ClientId,
    config: DirConfig,
    /// Held while attached (one session per client ID). `None`: read-only.
    lock: Option<File>,
    /// Read-only: `updates/` was there when the folder was opened (or
    /// `DirConfig::rejoin`), so [`check_folder`](Self::check_folder) requires
    /// it, not just the project directory. Always set when writable.
    has_updates: bool,
    own: BTreeMap<DocKey, OwnLog>,
    sources: BTreeMap<PathBuf, Source>,
    /// Union of the versions of everything read from or written to the folder.
    folder: BTreeMap<DocKey, VersionVector>,
    /// Documents whose own log lacks ops the session counts as written: a
    /// write failed, the log was deleted, cut short or replaced underneath us,
    /// or a snapshot too large to write held edits in no file. Nothing is
    /// appended to them until the session's snapshot rewrites the log (see
    /// [`DirTransport::fell_behind`]).
    behind: BTreeMap<DocKey, Behind>,
    /// Documents whose own log is of a newer format version than this build
    /// reads, and that version: the log is left as it is (not read, renamed,
    /// rewritten or appended to) and nothing is written for the document.
    newer: BTreeMap<DocKey, u64>,
    /// Documents of `newer` the session sent edits of that are in no file:
    /// sent once the log was found newer, or before, while the log lacked
    /// them (`behind`, `too_large`).
    refused: BTreeSet<DocKey>,
    /// Documents whose log would be the file of our log of another document
    /// (the value; [`DirTransport::refuse_same_files`]): nothing is written
    /// for them, and their edits are in no file.
    same_files: BTreeMap<DocKey, DocKey>,
    /// Documents whose log had to be rewritten from a snapshot (they were
    /// `behind`) that is larger than a log record, and that snapshot's
    /// size; or whose log lacks an update larger than a log record, and
    /// that update's size (the snapshot holds it, so it is at least as
    /// large, and none is asked for: [`DirTransport::oversized`]). The log
    /// has a gap: nothing more is written for them on this link, and no
    /// snapshot is asked for again. One that fits after all still rewrites
    /// the log. Never also in `behind` or `newer`.
    too_large: BTreeMap<DocKey, u64>,
    /// Those `too_large` for an update of that size (not only a snapshot).
    large_updates: BTreeSet<DocKey>,
    /// Documents whose snapshot to compact their log with (or to take over a
    /// departed client's log) is larger than a log record: this build cannot
    /// split one into several records. Their log is intact (a snapshot that
    /// held edits in no file made it fall behind instead) and appended to
    /// as usual, but no snapshot is asked for on this link to compact it or
    /// to take over another log with. A repair still asks for one (the log
    /// fell behind, see `behind`), again only every `BEHIND_MAX_DELAY`
    /// ([`Repair::Large`]). Until a snapshot that fits is written
    /// ([`settled`](DirTransport::settled)), or a repair's does not fit
    /// either, or an update larger than a record comes (then the document
    /// is `too_large`).
    unsplittable: BTreeSet<DocKey>,
    /// Our logs another program kept open at the last poll
    /// ([`StillRefused`]): what is in them did not come yet. They are tried
    /// again at `reread_at`, whatever the poll interval, and the first
    /// `Hello` waits for them: it says that everything came.
    unread: BTreeSet<DocKey>,
    reread_at: Option<Instant>,
    inbox: VecDeque<Message>,
    scanned: bool,
    poll_now: bool,
    last_poll: Option<Instant>,
    /// When the heartbeats were last looked at, with or without a scan.
    last_look: Option<Instant>,
    wake: Arc<AtomicBool>,
    /// The file system told of a log or a heartbeat somebody wrote.
    heard: Arc<AtomicBool>,
    /// Who has the project open, by their heartbeats, and whether their edits
    /// come with their live file ([`live`]).
    here: BTreeMap<PathBuf, bool>,
    last_error: Option<String>,
    /// Bumped whenever `last_error` changes or a document enters or leaves
    /// `newer`, `behind`, `too_large` or `unsplittable`
    /// ([`Transport::notes_seq`]): what [`Transport::notes`] says.
    notes_seq: u64,
    stats: DirStats,
    /// `(len, mtime)` of other clients' presence files when last read.
    presence_seen: BTreeMap<PathBuf, (u64, Option<SystemTime>)>,
    /// Our presence as last written (not a "left" one): written again with
    /// the documents we have logs of when we start one ([`announce_logs`](Self::announce_logs)).
    presence_written: Option<Message>,
    /// When the last cleanup pass started (set at the first scan).
    last_cleanup: Option<Instant>,
    /// The cleanup pass under way, if it did not finish in one poll.
    pass: Option<CleanupPass>,
    /// Cleanup summaries of logs, reused while a log's `(len, mtime)` is unchanged.
    summaries: BTreeMap<PathBuf, LogSummary>,
    /// Documents we asked our session to snapshot to take over a departed log,
    /// with the folder's version at the time: asked again only once it changed.
    absorbed: BTreeMap<DocKey, VersionVector>,
    /// Documents we asked our session for a snapshot of (to compact our log
    /// of it with, or to take over a departed client's log) and of which,
    /// since, no snapshot came, nor an update that was written or that is
    /// larger than a log record with ops our log lacks. A `SyncSession`
    /// sends the document's unsent edits as an update right before it
    /// answers: that first such update does not ask again (it may grow the
    /// log past the threshold, or double it, and the answer right behind it
    /// compacts it anyway, so a second whole snapshot would be exported for
    /// nothing). It counts as where the log was when we asked
    /// (`OwnLog::snapshot_requested`). One larger than a log record makes
    /// the document `too_large` and ends the wait
    /// ([`oversized`](Self::oversized)). Other updates leave the document
    /// here: one over the limit dropped because
    /// our log holds its ops already (a session's re-send after the
    /// folder's answer to its `Hello`), one taken while the log is `behind`
    /// or `too_large` (only a snapshot, which ends the wait, or a newer log
    /// found gets the document out of those), and one whose write failed or
    /// found our log gone (the log falls behind). Kept here
    /// rather than on our log: a takeover may ask for a document we have no
    /// log of yet (one only a departed client wrote to), whose first update
    /// starts our log.
    awaited: BTreeSet<DocKey>,
    /// Snapshots to compact or take over with, wanted but not asked for
    /// yet, and since when ([`DirConfig::activity`]).
    deferred: BTreeMap<DocKey, Instant>,
    /// The last reading of the file server's clock (`server_now`), and when.
    server_clock: Option<(Instant, SystemTime)>,
    /// The documents our session still holds ([`Transport::set_held_docs`],
    /// given before closing); `None`: every document. Only `close` reads
    /// it: what we know of the other documents' logs is kept.
    held: Option<BTreeSet<DocKey>>,
    /// Documents gone for good ([`Transport::forget`]: deleted branches,
    /// spec 5.7): our log of them deleted, the others' not read, and those
    /// of departed clients deleted by the cleanup (§4.7) without a takeover.
    forgotten: BTreeSet<DocKey>,
    #[cfg(feature = "watch")]
    _watcher: Option<notify::RecommendedWatcher>,
    /// The folders `_watcher` watches recursively; one made later (the first
    /// branch's `branches/`) is added on the poll its making wakes.
    #[cfg(feature = "watch")]
    watched: BTreeSet<PathBuf>,
}

impl std::fmt::Debug for DirTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirTransport")
            .field("root", &self.root)
            .field("client", &self.client)
            .field("docs", &self.folder.len())
            .finish_non_exhaustive()
    }
}

impl Drop for DirTransport {
    fn drop(&mut self) {
        // A file moved away takes the link offline before the session can
        // announce that it left. Stop its publisher while we still hold the
        // client lock, or our last heartbeat keeps the saved file open.
        if !self.is_read_only() && self.file.as_ref().is_some_and(FileBase::is_gone) {
            drop(self.live.take());
            let path = self
                .root
                .join(PRESENCE)
                .join(format!("{}.{PRESENCE_EXT}", self.client));
            let _ = fs::remove_file(path);
        }
    }
}

impl DirTransport {
    /// Attach to the project at `project` as `client`: its file, with the
    /// logs in the team folder next to it (made here, spec 4.10), or a
    /// `.bae` directory.
    ///
    /// Takes an advisory lock on `updates/<client>.lock` so two sessions on one
    /// machine cannot share a client ID ([`SyncError::ClientIdInUse`]). File
    /// systems without locking are accepted as they are. With the lock held,
    /// removes the temporary files a dead earlier session with this ID left.
    ///
    /// Creates `updates/` and `presence/` in the project directory if they
    /// are not there yet, never the project directory itself. With
    /// [`DirConfig::rejoin`] `updates/` must be there already: a folder
    /// without it fails with [`SyncError::Io`] of kind `NotFound`, and
    /// nothing is created (spec 7.4); with [`DirConfig::first`] it is made if
    /// the project is there.
    ///
    /// Blocks: besides creating directories on the share, a lock that is held
    /// is retried for up to 2 seconds before `ClientIdInUse` (another client's
    /// cleanup pass holds it for a moment while it deletes one of our files,
    /// §4.7). Call it off the UI thread, e.g. on the thread that then hands the
    /// transport to [`crate::ThreadedTransport::spawn`].
    pub fn open(
        project: impl AsRef<Path>,
        client: ClientId,
        config: DirConfig,
    ) -> Result<Self, SyncError> {
        let mut place = place(project.as_ref());
        // A project that is one file: the file says whether the project is
        // there, its team folder is made whenever somebody opens it.
        let file = match place.file {
            Some(_) => Some(FileBase::open(&mut place, true)?),
            None if !place.root.is_dir() => return Err(SyncError::NotADirectory(place.root)),
            None => None,
        };
        let root = place.root;
        let updates = root.join(UPDATES);
        if config.rejoin && file.is_none() {
            require_updates(&root, config.first)?;
        } else {
            make_dir(&updates)?;
        }
        make_dir(&root.join(PRESENCE))?;
        let (lock, locked) = lock_client(&updates.join(format!("{client}.{LOCK_EXT}")), &client)?;
        let mut t = Self::new(root, client, config, Some(lock), locked);
        t.file = file;
        Ok(t)
    }

    /// Attach to `project` without writing anything, for a folder whose
    /// `updates/` this user cannot write ([`DirTransport::open`] fails with
    /// [`SyncError::Io`] of kind `PermissionDenied` or `ReadOnlyFilesystem`,
    /// and a file of one's own cannot be created there either:
    /// `PermissionDenied` alone can also be a lock file that is being
    /// deleted, see `docs/spec/sync.md` 7.5).
    /// Everyone's logs are read as usual, this client's own (from earlier
    /// sessions) like the others'. Nothing is written: sending edits
    /// (`Updates`, `Snapshot`) fails, our presence is not published, no lock is
    /// taken, and there is no cleanup of departed clients' files (§4.7: no
    /// compaction, no absorbing, nothing deleted, not even stale presence
    /// files). Run the session without [`crate::SessionConfig::send_data`].
    ///
    /// A folder with no `updates/` yet is joined (nobody wrote to it yet),
    /// except with [`DirConfig::rejoin`]: then it fails like
    /// [`open`](Self::open). If `updates/` is there, later polls require it
    /// ([`check_folder`](Self::check_folder)).
    pub fn open_read_only(
        project: impl AsRef<Path>,
        client: ClientId,
        config: DirConfig,
    ) -> Result<Self, SyncError> {
        let mut place = place(project.as_ref());
        let file = match place.file {
            Some(_) => Some(FileBase::open(&mut place, false)?),
            None if !place.root.is_dir() => return Err(SyncError::NotADirectory(place.root)),
            None => None,
        };
        let root = place.root;
        let updates = root.join(UPDATES);
        let has_updates = if config.rejoin && file.is_none() {
            require_dir(&updates)?;
            true
        } else {
            updates.is_dir()
        };
        let mut t = Self::new(root, client, config, None, false);
        t.has_updates = has_updates;
        t.file = file;
        Ok(t)
    }

    /// Whether `client` may write in the `updates/` folder of `project`:
    /// creates and deletes a file of its own there (`<client>.tmp-<random>`;
    /// if the delete fails, the next [`open`](Self::open) of this client
    /// removes it, holding the lock, with its other temporary files
    /// ([`remove_leftovers`](Self::remove_leftovers)), and so does the cleanup
    /// of §4.7 where it is turned on, `DirConfig::inactive_after`). `Ok(false)`:
    /// creating it was refused (`PermissionDenied`, `ReadOnlyFilesystem`), or
    /// `updates/` does not exist (so [`open`](Self::open) could not create
    /// it). Other errors are returned as they are.
    ///
    /// [`open`](Self::open) failing with `PermissionDenied` does not say that
    /// much on its own: on Windows (and SMB shares served by it) opening a
    /// lock file that another client's cleanup deleted while holding it open
    /// gives that error until the deletion completes, after any wait. Blocks
    /// like `open` (a few round trips to the file server).
    pub(crate) fn probe_writable(project: &Path, client: &ClientId) -> io::Result<bool> {
        let Place { root, file, .. } = place(project);
        if file.as_deref().is_some_and(single::is_read_only) {
            return Ok(false);
        }
        if file.is_some() && !root.join(UPDATES).is_dir() {
            // Nobody has it open: whether the folder can be made.
            return Ok(
                match make_dir(&root).and_then(|()| make_dir(&root.join(UPDATES))) {
                    Ok(()) => true,
                    Err(SyncError::Io { source, .. })
                        if !matches!(
                            source.kind(),
                            io::ErrorKind::PermissionDenied
                                | io::ErrorKind::ReadOnlyFilesystem
                                | io::ErrorKind::NotFound
                        ) =>
                    {
                        return Err(source);
                    }
                    Err(_) => false,
                },
            );
        }
        let probe = write_probe_path(&root, client);
        match OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(f) => {
                drop(f);
                let _ = fs::remove_file(&probe);
                Ok(true)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied
                        | io::ErrorKind::ReadOnlyFilesystem
                        | io::ErrorKind::NotFound
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Whether [`open`](Self::open) can open `client`'s lock file in
    /// `project` for writing: `Ok(true)` also when there is none (whether it
    /// can be created is what [`probe_writable`](Self::probe_writable)
    /// says), `Ok(false)` when opening it is refused (`PermissionDenied`,
    /// `ReadOnlyFilesystem`: a read-only file, another user's, or on Windows
    /// one being deleted). Opens it without locking or changing it. Blocks.
    pub(crate) fn probe_lock(project: &Path, client: &ClientId) -> io::Result<bool> {
        let Place { root, .. } = place(project);
        let path = root.join(UPDATES).join(format!("{client}.{LOCK_EXT}"));
        match OpenOptions::new().write(true).open(&path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// `leftovers`: remove the temporary files of an earlier session of ours
    /// ([`remove_leftovers`](Self::remove_leftovers)); only while we hold
    /// `lock`.
    fn new(
        root: PathBuf,
        client: ClientId,
        config: DirConfig,
        lock: Option<File>,
        leftovers: bool,
    ) -> Self {
        let mut t = DirTransport {
            to_start: Vec::new(),
            live: None,
            root,
            file: None,
            others: BTreeMap::new(),
            client,
            config,
            has_updates: lock.is_some(),
            lock,
            own: BTreeMap::new(),
            sources: BTreeMap::new(),
            folder: BTreeMap::new(),
            behind: BTreeMap::new(),
            newer: BTreeMap::new(),
            refused: BTreeSet::new(),
            same_files: BTreeMap::new(),
            too_large: BTreeMap::new(),
            large_updates: BTreeSet::new(),
            unsplittable: BTreeSet::new(),
            unread: BTreeSet::new(),
            reread_at: None,
            inbox: VecDeque::new(),
            scanned: false,
            poll_now: true,
            last_poll: None,
            last_look: None,
            wake: Arc::new(AtomicBool::new(false)),
            heard: Arc::default(),
            here: BTreeMap::new(),
            last_error: None,
            notes_seq: 0,
            stats: DirStats::default(),
            presence_seen: BTreeMap::new(),
            presence_written: None,
            last_cleanup: None,
            pass: None,
            summaries: BTreeMap::new(),
            absorbed: BTreeMap::new(),
            awaited: BTreeSet::new(),
            deferred: BTreeMap::new(),
            server_clock: None,
            held: None,
            forgotten: BTreeSet::new(),
            #[cfg(feature = "watch")]
            _watcher: None,
            #[cfg(feature = "watch")]
            watched: BTreeSet::new(),
        };
        if leftovers {
            t.remove_leftovers();
        }
        #[cfg(feature = "watch")]
        if t.config.watch {
            t.start_watcher();
        }
        t
    }

    /// Delete the temporary files (`<client>.tmp-*` in `updates/**` and
    /// `presence/`) an earlier session with our client ID left when its
    /// process died between writing and renaming them (a compaction, a
    /// presence heartbeat, a clock probe), or whose delete failed (the write
    /// probe, [`probe_writable`](Self::probe_writable)). Others' cleanup
    /// passes only delete them once they are `inactive_after` old (§4.7), and
    /// only where one runs, so until then every crash at the wrong moment
    /// would leave one more. Only done while we hold the client ID's lock, so
    /// no live session of ours is writing them; a write probe of ours going on
    /// just then (another process that wants to attach as us) only creates and
    /// deletes its file, and does not mind that it is gone.
    fn remove_leftovers(&mut self) {
        let prefix = format!("{}{TMP_MARK}", self.client);
        let mut files = Vec::new();
        for dir in [UPDATES, PRESENCE] {
            walk_files(&self.root.join(dir), String::new(), 0, &mut files);
        }
        for (_, name, path) in files {
            if name.starts_with(&prefix) {
                match fs::remove_file(&path) {
                    Ok(()) => self.stats.stale_files_removed += 1,
                    Err(e) => self.note_cleanup_error(&path, e),
                }
            }
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Opened with [`open_read_only`](Self::open_read_only).
    pub fn is_read_only(&self) -> bool {
        self.lock.is_none()
    }

    /// The folder had `updates/` when it was opened (always, when writable):
    /// a later open of it by the same connection is a
    /// [`DirConfig::rejoin`].
    pub fn has_updates(&self) -> bool {
        self.has_updates
    }

    pub fn client(&self) -> &ClientId {
        &self.client
    }

    pub fn stats(&self) -> &DirStats {
        &self.stats
    }

    /// The most recent I/O problem that was skipped (unreadable file, network
    /// hiccup). Polling continues regardless.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Documents this transport takes edits of but does not write (yet), and
    /// why, each once (spec 4.3; also in [`Transport::notes`]):
    ///
    /// - [`NotWritten::NewerFormat`]: our own log of it is of a newer format
    ///   version than this build reads (a newer BAE ran as this client ID).
    ///   Edits the session sends for it are taken and not written
    ///   ([`close`](Transport::close) then fails). Known once the first scan
    ///   read our logs (the first `recv`), or the first write to the
    ///   document found it.
    /// - [`NotWritten::Rewriting`]: our log of it lacks edits (it was
    ///   deleted, cut short or replaced underneath us, a write failed, or
    ///   a snapshot too large to write held edits in no file), so we asked
    ///   our session for a snapshot to rewrite it with. Until that is
    ///   written nothing is appended (the session counts the edits as
    ///   written all the same) and `close` fails.
    /// - [`NotWritten::TooLarge`]: that snapshot was larger than a log
    ///   record, or our log lacks an update that was (the snapshot holds
    ///   it, so none is asked for). Nothing more is written for it on this
    ///   link and `close` fails, unless a snapshot that fits comes after
    ///   all.
    pub fn not_written(&self) -> Vec<(DocKey, NotWritten)> {
        let newer = self
            .newer
            .iter()
            .map(|(doc, &version)| (doc.clone(), NotWritten::NewerFormat { version }));
        let too_large = self
            .too_large
            .iter()
            .map(|(doc, &size)| (doc.clone(), NotWritten::TooLarge { size }));
        let behind = self
            .behind
            .keys()
            .map(|doc| (doc.clone(), NotWritten::Rewriting));
        let same_files = self
            .same_files
            .keys()
            .map(|doc| (doc.clone(), NotWritten::SameFiles));
        let mut out: Vec<_> = newer
            .chain(too_large)
            .chain(behind)
            .chain(same_files)
            .collect();
        out.cold_sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Documents whose log is written as usual but not compacted: their
    /// snapshot is larger than a log record, so no snapshot is asked for on
    /// this link to compact their log (or to take over a departed client's
    /// log with), and the log keeps growing with edits (spec 4.3). Nothing
    /// is missing from the log because of it. A document stays listed until
    /// a snapshot that fits is written (one asked for to repair its log, for
    /// example); if its log falls behind meanwhile, it is also listed by
    /// [`not_written`](Self::not_written) as [`NotWritten::Rewriting`] until
    /// then, and moves there as [`NotWritten::TooLarge`] if the repair's
    /// snapshot does not fit either (or at once, for an update larger than
    /// a log record), or as [`NotWritten::NewerFormat`] if its log turns
    /// out to be of a newer format. Also in [`Transport::notes`].
    pub fn not_compacted(&self) -> Vec<DocKey> {
        self.unsplittable.iter().cloned().collect()
    }

    fn set_error(&mut self, error: String) {
        self.last_error = Some(error);
        self.notes_seq += 1;
    }

    /// What [`Transport::notes`] lists changed (`newer`, `behind`,
    /// `too_large`, `unsplittable`): a `ThreadedTransport` copies the notes
    /// only when [`Transport::notes_seq`] moved.
    fn notes_changed(&mut self) {
        self.notes_seq += 1;
    }

    /// The largest record payload we write (`DirConfig::record_limit`, at
    /// most what readers take).
    fn record_limit(&self) -> usize {
        self.config.record_limit.min(MAX_RECORD)
    }

    /// `msg` as a record of our log, or `Err(size)` if it is larger than a
    /// record may be (`msg` is not copied then).
    fn record_of(&self, msg: &Message) -> Result<Vec<u8>, usize> {
        let size = msg.encoded_len();
        if size > self.record_limit() {
            return Err(size);
        }
        encode_record(&msg.encode(), self.record_limit()).map_err(|e| e.size)
    }

    /// Path of this client's log for `doc`.
    pub fn log_path(&self, doc: &DocKey) -> PathBuf {
        self.doc_dir(doc).join(format!("{}.{LOG_EXT}", self.client))
    }

    /// Look for changes on the next [`Transport::recv`] instead of waiting for the
    /// poll interval.
    pub fn poll_soon(&self) {
        self.wake.store(true, Ordering::Relaxed);
    }

    fn doc_dir(&self, doc: &DocKey) -> PathBuf {
        self.root.join(UPDATES).join(doc.as_str())
    }

    /// Create the directory of `doc`'s logs where it is missing, one level at
    /// a time below `updates/` (`anim/shot010`: `updates/anim`, then
    /// `updates/anim/shot010`), and never `updates/` or the project
    /// directory: a folder that went away (a NAS share unmounted) is not
    /// recreated on the local disk with our log in it, where nobody reads it
    /// and where it would keep the real folder from coming back. A missing
    /// `updates/` fails the write with `NotFound` (spec 4.3, 4.4).
    fn make_doc_dir(&self, doc: &DocKey) -> Result<PathBuf, SyncError> {
        let mut dir = self.root.join(UPDATES);
        for part in doc.as_str().split('/') {
            dir.push(part);
            make_dir(&dir)?;
        }
        Ok(dir)
    }

    #[cfg(feature = "watch")]
    fn start_watcher(&mut self) {
        use notify::{RecursiveMode, Watcher};
        let (wake, heard) = (self.wake.clone(), self.heard.clone());
        let ours = format!("{}.", self.client);
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else {
                return;
            };
            // The live files are followed by their own readers, and what we
            // write is no news. (One of ours that goes is.)
            let gone = matches!(event.kind, notify::EventKind::Remove(_));
            let ext = |p: &Path| p.extension().and_then(|e| e.to_str()).map(str::to_owned);
            let news = |p: &&PathBuf| {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                ext(p).as_deref() != Some(live::LIVE_EXT) && (gone || !name.starts_with(&ours))
            };
            let mut news = event.paths.iter().filter(news).peekable();
            if news.peek().is_none() && !event.paths.is_empty() {
                return;
            }
            let written = !gone
                && !event.paths.is_empty()
                && news.all(|p| {
                    let ext = ext(p).unwrap_or_default();
                    ext == LOG_EXT || ext == PRESENCE_EXT || ext.starts_with("tmp-")
                });
            let flag = if written { &heard } else { &wake };
            flag.store(true, Ordering::Relaxed);
        });
        match watcher {
            Ok(mut w) => {
                // The project folder itself, for the folders made in it later.
                if self.root.is_dir()
                    && let Err(e) = w.watch(&self.root, RecursiveMode::NonRecursive)
                {
                    self.set_error(format!("watch {}: {e}", self.root.display()));
                }
                self._watcher = Some(w);
                self.watch_new_dirs();
            }
            Err(e) => self.set_error(format!("file watcher: {e}")),
        }
    }

    /// Watch the folders a poll reads that are there now and not watched
    /// yet. `branches/` is only made with the first branch saved, and
    /// `sublayers/` may be made after the link opened: they used to go
    /// unwatched for the rest of the link, read only every poll interval.
    #[cfg(feature = "watch")]
    fn watch_new_dirs(&mut self) {
        use notify::{RecursiveMode, Watcher};
        let Some(w) = self._watcher.as_mut() else {
            return;
        };
        let mut failed = Vec::new();
        for dir in [
            self.root.join(UPDATES),
            self.root.join(SUBLAYERS),
            self.root.join(crate::lines::BRANCHES_DIR),
            self.root.join(PRESENCE),
        ] {
            if self.watched.contains(&dir) || !dir.is_dir() {
                continue;
            }
            match w.watch(&dir, RecursiveMode::Recursive) {
                Ok(()) => {
                    self.watched.insert(dir);
                }
                Err(e) => failed.push(format!("watch {}: {e}", dir.display())),
            }
        }
        for error in failed {
            self.set_error(error);
        }
    }

    // ---- reading ----

    /// The folder is there: one that is gone (a NAS share unmounted, a
    /// drive pulled out) or cannot be read fails the link instead of
    /// reading as empty, so the connection goes offline, retries, and
    /// catches up once the folder is back (spec 4.4, 7.4). What is checked
    /// is `updates/` (the project directory only for a folder opened
    /// read-only before anyone wrote to it): an empty directory left in the
    /// folder's place (the mount point of an unmounted share) is not the
    /// folder. Nor is one that somebody deleted and somebody else made again
    /// since we last looked: our lock file is not the one we hold, and what we
    /// write to the files we have open reaches nobody.
    fn check_folder(&self) -> Result<(), SyncError> {
        if let Some(file) = self.file.as_ref().filter(|f| f.is_gone()) {
            // Moved away or deleted, and not found under another name: edits
            // from now on would never get into it.
            return Err(SyncError::io(&file.path)(io::ErrorKind::NotFound.into()));
        }
        if let (Some(file), false) = (&self.file, self.has_updates) {
            // Opened read-only while nobody had the project open.
            return match fs::metadata(&file.path) {
                Ok(_) => Ok(()),
                Err(e) => Err(SyncError::io(&file.path)(e)),
            };
        }
        if !self.has_updates {
            // Opened read-only before anyone wrote to it: no `updates/` yet.
            return require_dir(&self.root);
        }
        let updates = self.root.join(UPDATES);
        require_dir(&updates)?;
        let path = updates.join(format!("{}.{LOCK_EXT}", self.client));
        match &self.lock {
            Some(lock) if !is_still_at(lock, &path) => Err(SyncError::io(&path)(io::Error::new(
                io::ErrorKind::NotFound,
                "the shared folder was deleted and made again",
            ))),
            _ => Ok(()),
        }
    }

    fn poll(&mut self) {
        self.stats.polls += 1;
        #[cfg(feature = "watch")]
        self.watch_new_dirs();
        let full = self.config.full_check_every > 0
            && self
                .stats
                .polls
                .is_multiple_of(u64::from(self.config.full_check_every));
        let found = walk(&self.root.join(UPDATES), LOG_EXT);
        // A single file has the base snapshots in it. (A team folder that was
        // the project's own folder may still have old ones: not read.)
        let (bases, branch_bases) = if self.file.is_some() {
            (Vec::new(), Vec::new())
        } else {
            (
                walk(&self.root.join(SUBLAYERS), SNAPSHOT_EXT),
                walk(&self.root.join(crate::lines::BRANCHES_DIR), SNAPSHOT_EXT),
            )
        };
        let mut unread = BTreeSet::new();
        for (dir_rel, stem, path) in found {
            let Ok(doc) = DocKey::parse(&dir_rel) else {
                continue;
            };
            if self.forgotten.contains(&doc) {
                continue;
            }
            if stem == self.client.as_str() && !self.is_read_only() {
                if !self.has_own_log(&doc) {
                    let r = self.adopt_own(&doc, &path);
                    if r.as_ref().is_err_and(still_refused) {
                        unread.insert(doc);
                    }
                    self.note(r);
                }
                continue;
            }
            self.sources.entry(path.clone()).or_insert_with(|| Source {
                doc,
                kind: SourceKind::Log,
                generation: None,
                offset: 0,
                seen: None,
            });
            let r = self.read_source(&path, full);
            self.note(r);
        }
        for (dir_rel, stem, path) in bases {
            let id = if dir_rel.is_empty() {
                stem
            } else {
                format!("{dir_rel}/{stem}")
            };
            if let Ok(doc @ DocKey::Sublayer(_)) = DocKey::parse(&id) {
                self.read_base(doc, path, full);
            }
        }
        for (dir_rel, stem, path) in branch_bases {
            let key = format!("{}{dir_rel}/{stem}", DocKey::BRANCH_PREFIX);
            if let Ok(doc @ DocKey::Branch(_)) = DocKey::parse(&key)
                && !self.forgotten.contains(&doc)
            {
                self.read_base(doc, path, full);
            }
        }
        self.poll_presence();
        let r = self.poll_file();
        self.note(r);
        self.note_others();
        let history = self.root.join(crate::history::HISTORY_FILE);
        if self.file.is_none() && history.is_file() {
            self.sources
                .entry(history.clone())
                .or_insert_with(|| Source {
                    doc: DocKey::History,
                    kind: SourceKind::Base,
                    generation: None,
                    offset: 0,
                    seen: None,
                });
            let r = self.read_source(&history, full);
            self.note(r);
        }
        self.reread_at = (!unread.is_empty()).then(|| Instant::now() + REREAD);
        if self.unread != unread {
            self.unread = unread;
            self.notes_changed();
        }
        if !self.scanned && self.unread.is_empty() {
            if let Some(live) = &self.live {
                live.announce(self.own.keys().cloned());
            }
            self.scanned = true;
            self.last_cleanup = Some(Instant::now());
            self.inbox.push_back(self.hello());
        } else if self.scanned {
            self.maybe_cleanup();
        }
    }

    /// The base snapshots of a project that is one file, whenever somebody
    /// saved it.
    fn poll_file(&mut self) -> Result<(), SyncError> {
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        let before = file.notes.clone();
        let stamp = file.look()?;
        // Followed to its new name.
        let moved = file.notes != before;
        let docs = if stamp.is_none() || file.seen == stamp || SavingLock::is_held(&file.path) {
            // (While a save is written at its end, every look is another.)
            Vec::new()
        } else {
            let docs = file.read()?;
            file.seen = stamp;
            docs
        };
        if moved {
            self.notes_changed();
        }
        for (doc, version, data) in docs {
            if !self.forgotten.contains(&doc) {
                self.deliver(Message::Snapshot { doc, version, data });
            }
        }
        Ok(())
    }

    /// Whether somebody else's edits wait in the folder to get into the
    /// project's file ([`FileNotes::others_unsaved`]).
    fn note_others(&mut self) {
        let Some(file) = &mut self.file else {
            return;
        };
        let unsaved = self.others.iter().any(|(doc, claim)| {
            !self.forgotten.contains(doc)
                && !file.versions.get(doc).is_some_and(|v| v.includes_vv(claim))
        });
        if file.notes.others_unsaved != unsaved {
            file.notes.others_unsaved = unsaved;
            self.notes_changed();
        }
    }

    fn note(&mut self, r: Result<(), SyncError>) {
        if let Err(e) = r {
            self.set_error(e.to_string());
        }
    }

    fn hello(&self) -> Message {
        Message::hello(
            ClientId::new(FOLDER_CLIENT).expect("valid"),
            self.folder
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    }

    /// Read other clients' `presence/<client>.presence` heartbeat files that
    /// changed. Files older than twice their TTL belong to clients that are gone.
    fn poll_presence(&mut self) {
        let dir = self.root.join(PRESENCE);
        let Ok(entries) = fs::read_dir(&dir) else {
            return;
        };
        let now = local_now();
        let mut named = Vec::new();
        let mut beating = BTreeSet::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(owner) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let motion = match path.extension().and_then(|e| e.to_str()) {
                Some(PRESENCE_EXT) => false,
                Some(live::LIVE_EXT) if !self.is_read_only() => true,
                _ => continue,
            };
            if owner.eq_ignore_ascii_case(self.client.as_str()) || ClientId::new(owner).is_err() {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mtime = meta.modified().ok();
            let stamp = (meta.len(), mtime);
            let age = mtime
                .and_then(|m| now.duration_since(m).ok())
                .unwrap_or_default();
            // Read-only: nothing is deleted (nor the server's clock probed with a
            // file written for it); such a file is read like any other, and its
            // TTL below decides.
            if age > PRESENCE_GC && !self.is_read_only() {
                // Only by the file server's clock: one of ours that runs a day
                // fast must not delete running clients' heartbeats, which the
                // cleanup (§4.7) takes as their sign of life.
                let old = self.server_now_cached().is_some_and(|server| {
                    mtime
                        .and_then(|m| server.duration_since(m).ok())
                        .is_some_and(|age| age > PRESENCE_GC)
                });
                if old {
                    // A reconnect creates its slots before the first heartbeat.
                    // Never unlink them while their writer holds the client lock.
                    let guard = self.lock_owner(owner);
                    if !matches!(guard, OwnerLock::Busy) {
                        if motion {
                            if fs::metadata(path.with_extension(PRESENCE_EXT))
                                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                            {
                                let _ = fs::remove_file(&path);
                            }
                        } else if fs::remove_file(&path).is_ok() {
                            self.presence_seen.remove(&path);
                            let _ = fs::remove_file(path.with_extension(live::LIVE_EXT));
                        }
                    }
                    continue;
                }
            }
            if !motion && age < GONE_AFTER {
                beating.insert(path.clone());
            }
            if motion || self.presence_seen.get(&path) == Some(&stamp) {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let (records, _) = parse_records(&bytes);
            let Some(msg) = records.first().and_then(|p| Message::decode(p).ok()) else {
                // Half-visible rewrite: try again on the next poll.
                continue;
            };
            self.presence_seen.insert(path.clone(), stamp);
            if let Message::Presence { client, ttl_ms, .. } = &msg {
                if age > Duration::from_millis(u64::from(*ttl_ms)) * 2 {
                    continue;
                }
                if let Some(Message::Hello {
                    client: owner,
                    versions,
                    ..
                }) = records.get(1).and_then(|p| Message::decode(p).ok())
                    && owner == *client
                {
                    named.extend(versions.into_iter().map(|(doc, _)| (doc, owner.clone())));
                }
                let ready = records.last() == Some(&live::READY);
                if let Message::Presence {
                    seq,
                    state: Some(_),
                    ..
                } = &msg
                {
                    self.here.insert(path.clone(), ready);
                    if let Some(live) = self.live.as_ref().filter(|_| ready) {
                        live.peer(&path, client.clone(), *seq);
                    }
                } else {
                    self.here.remove(&path);
                }
                self.inbox.push_back(msg);
            }
        }
        self.here.retain(|path, _| beating.contains(path));
        for (doc, owner) in named {
            self.read_named_log(doc, &owner);
        }
    }

    /// Read `owner`'s log of `doc`, which their presence names, by its path
    /// if a listing has not shown it yet (#1222): macOS's SMB client lists a
    /// folder from its cache until the folder's cached attributes expire (up
    /// to 30 s, a tenth of the time since the folder last changed), and a
    /// lookup of a name not there yet is cached as missing just as long. A
    /// path looked up only once its owner says it is there is not.
    fn read_named_log(&mut self, doc: DocKey, owner: &ClientId) {
        if owner == &self.client || self.forgotten.contains(&doc) {
            return;
        }
        let path = self.doc_dir(&doc).join(format!("{owner}.{LOG_EXT}"));
        if self.sources.contains_key(&path) {
            return;
        }
        self.sources.insert(
            path.clone(),
            Source {
                doc,
                kind: SourceKind::Log,
                generation: None,
                offset: 0,
                seen: None,
            },
        );
        let r = self.read_source(&path, false);
        self.note(r);
    }

    /// Publish our presence by rewriting our heartbeat file (temporary file +
    /// rename). Leaving writes a "left" record so others react at once instead of
    /// waiting for the TTL; untouched files are deleted after a day by anyone.
    ///
    /// One larger than a log record is not written (`last_error` says so):
    /// presence is transient, others see the last one written until it
    /// expires, and an error would end a `ThreadedTransport`'s link.
    fn write_presence(&mut self, msg: &Message) -> Result<(), SyncError> {
        let Message::Presence { client, .. } = msg else {
            return Ok(());
        };
        if client != &self.client {
            return Ok(());
        }
        let dir = self.root.join(PRESENCE);
        let path = dir.join(format!("{}.{PRESENCE_EXT}", self.client));
        let mut bytes = match encode_record(&msg.encode(), self.record_limit()) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.set_error(format!(
                    "{}: our presence is not written: {e}",
                    path.display()
                ));
                return Ok(());
            }
        };
        let here = matches!(msg, Message::Presence { state: Some(_), .. });
        self.presence_written = here.then(|| msg.clone());
        // A second record: the documents we have logs of, as a `Hello` with
        // no versions. A reader opens those logs by their paths, also before
        // a listing of their folder shows them (#1222); one from before this
        // reads the first record only.
        if here && !self.own.is_empty() {
            let docs = self.own.keys().map(|d| (d.clone(), VersionVector::new()));
            let logs = Message::hello(self.client.clone(), docs.collect());
            if let Ok(record) = encode_record(&logs.encode(), self.record_limit()) {
                bytes.extend(record);
            }
        }
        // Never the project directory: one that went away is not recreated.
        // Nor into an empty directory left in its place (the mount point of
        // an unmounted share) between two polls: files there would be hidden
        // by the next mount and keep the folder from being moved back. Nor
        // `presence/` itself: `open` made it, and making it here could put
        // it into such an empty directory if the share went away right after
        // `check_folder` looked. A `presence/` deleted underneath us fails
        // this write (the link), and the next `open` makes it again.
        self.check_folder()?;
        let tmp = dir.join(format!("{}.tmp-{}", self.client, new_generation()));
        let write = || -> io::Result<()> {
            fs::write(&tmp, &bytes)?;
            fs::rename(&tmp, &path)
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&tmp);
            SyncError::io(&path)(e)
        })
    }

    fn deliver(&mut self, msg: Message) {
        if let Message::Updates { doc, version, .. } | Message::Snapshot { doc, version, .. } = &msg
        {
            self.folder.entry(doc.clone()).or_default().merge(version);
            self.stats.records_read += 1;
            self.inbox.push_back(msg);
        }
    }

    /// Read a base snapshot of `doc` (a source from now on).
    fn read_base(&mut self, doc: DocKey, path: PathBuf, full: bool) {
        self.sources.entry(path.clone()).or_insert_with(|| Source {
            doc,
            kind: SourceKind::Base,
            generation: None,
            offset: 0,
            seen: None,
        });
        let r = self.read_source(&path, full);
        self.note(r);
    }

    fn read_source(&mut self, path: &Path, full: bool) -> Result<(), SyncError> {
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.sources.remove(path);
                return Ok(());
            }
            Err(e) => return Err(SyncError::io(path)(e)),
        };
        let stamp = (meta.len(), meta.modified().ok());
        let src = self.sources.get_mut(path).expect("registered");
        if !full && src.seen == Some(stamp) {
            return Ok(());
        }
        let mut out = Vec::new();
        let is_log = src.kind == SourceKind::Log;
        match src.kind {
            SourceKind::Base => {
                let bytes = fs::read(path).map_err(SyncError::io(path))?;
                // A half-visible file fails the checksum: retry on the next poll.
                let Ok(meta) = LoroDoc::decode_import_blob_meta(&bytes, true) else {
                    return Ok(());
                };
                src.seen = Some(stamp);
                out.push(Message::Snapshot {
                    doc: src.doc.clone(),
                    version: meta.partial_end_vv,
                    data: bytes,
                });
            }
            SourceKind::Log => {
                let mut f = open_log_to_read(path).map_err(SyncError::io(path))?;
                let Some((header, header_len)) =
                    read_header(&mut f).map_err(SyncError::io(path))?
                else {
                    // Header not readable yet (or a newer format): try again later.
                    return Ok(());
                };
                if header.doc != src.doc.as_str() {
                    // Another spelling of the document's folder (spec 4.1):
                    // the log is of the document its header names.
                    match DocKey::parse(&header.doc) {
                        Ok(named) if file_key(&named) == file_key(&src.doc) => src.doc = named,
                        _ => return Ok(()),
                    }
                }
                if src.generation.as_deref() != Some(header.generation.as_str()) {
                    src.generation = Some(header.generation);
                    src.offset = header_len;
                }
                f.seek(SeekFrom::Start(src.offset))
                    .map_err(SyncError::io(path))?;
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).map_err(SyncError::io(path))?;
                let (payloads, consumed) = parse_records(&buf);
                src.offset += consumed as u64;
                // Bytes after the last whole record: one still being written,
                // or zeros where the length grew before the data arrived (an
                // SMB client, #1242). Not data and not damage: read from
                // there again on the next poll, even if the file looks the
                // same then.
                if consumed == buf.len() {
                    src.seen = Some(stamp);
                }
                if let Some(live) = &self.live
                    && consumed != 0
                {
                    live.log(path, f, src.offset);
                }
                out.extend(payloads.into_iter().filter_map(|p| Message::decode(p).ok()));
            }
        }
        for msg in out {
            if is_log
                && let Message::Updates { doc, version, .. }
                | Message::Snapshot { doc, version, .. } = &msg
            {
                self.others.entry(doc.clone()).or_default().merge(version);
            }
            self.deliver(msg);
        }
        Ok(())
    }

    /// Watch the logs `owner` wrote to last without waiting for the next scan:
    /// they are dragging something, and where they let go of it is one record
    /// after a while without any.
    fn follow_logs(&self, owner: &ClientId) {
        let Some(live) = &self.live else {
            return;
        };
        let name = format!("{owner}.{LOG_EXT}");
        let mut logs: Vec<_> = self
            .sources
            .iter()
            .filter(|(path, s)| {
                matches!(s.kind, SourceKind::Log)
                    && s.generation.is_some()
                    && path
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            })
            .collect();
        logs.cold_sort_by_key(|(_, s)| std::cmp::Reverse(s.seen.and_then(|(_, written)| written)));
        for (path, s) in logs.into_iter().take(4) {
            if let Ok(file) = open_log_to_read(path) {
                live.log(path, file, s.offset);
            }
        }
    }

    /// Read this client's existing log for `doc` (left by an earlier session):
    /// deliver its records, cut off a torn tail, and continue appending to it.
    ///
    /// A log of a newer format version (a newer build ran as this client, and
    /// this one is older) is not ours to touch: it may be all that holds some
    /// ops (since §4.7, those of deleted logs too). It is not read, renamed or
    /// rewritten, and nothing is written for `doc` (see `newer`).
    ///
    /// A program that has the log open for a moment is waited for
    /// ([`transient`]). One that keeps it: `unread`, and from then on only
    /// one try per poll, so that the other documents' edits do not wait each
    /// time.
    fn adopt_own(&mut self, doc: &DocKey, path: &Path) -> Result<(), SyncError> {
        let wait = match self.unread.contains(doc) {
            true => Duration::ZERO,
            false => TRANSIENT_WAIT,
        };
        let open = transient_for(wait, path, || File::open(path));
        let mut f = open.map_err(SyncError::io(path))?;
        let header = read_header_kind(&mut f).map_err(SyncError::io(path))?;
        let mut doc = doc.clone();
        let doc = &mut doc;
        let (header, header_len) = match header {
            Header::Known(h, len) if h.doc == doc.as_str() => (h, len),
            // Our log of a document whose name differs from `doc` only in
            // case or Unicode normalization form: the folder lists it with
            // the spelling its folder was made with (spec 4.1). It is that
            // document's log, not a damaged one.
            Header::Known(h, len) if file_key_of(&h.doc) == file_key(doc) => {
                let Ok(named) = DocKey::parse(&h.doc) else {
                    return Ok(());
                };
                if self.own.contains_key(&named) || self.newer.contains_key(&named) {
                    return Ok(());
                }
                *doc = named;
                (h, len)
            }
            Header::Newer(version) => {
                drop(f);
                self.found_newer(doc, path, version);
                return Ok(());
            }
            _ => {
                // Unreadable: keep it for inspection, start a new log on the
                // next write.
                drop(f);
                let aside = path.with_extension(format!("corrupt-{}", new_generation()));
                transient(path, || fs::rename(path, &aside)).map_err(SyncError::io(path))?;
                return Ok(());
            }
        };
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(SyncError::io(path))?;
        drop(f);
        let (payloads, consumed) = parse_records(&buf);
        let msgs: Vec<Message> = payloads
            .iter()
            .filter_map(|p| Message::decode(p).ok())
            .collect();
        let first_snapshot = match (msgs.first(), payloads.first()) {
            (Some(Message::Snapshot { .. }), Some(p)) => (RECORD_HEADER + p.len()) as u64,
            _ => 0,
        };
        let good = header_len + consumed as u64;
        if consumed < buf.len() {
            transient(path, || OpenOptions::new().write(true).open(path))
                .and_then(|f| f.set_len(good))
                .map_err(SyncError::io(path))?;
            self.stats.repairs += 1;
        }
        let mut vmax = VersionVector::new();
        let mut foreign = msgs.len() < payloads.len();
        for msg in &msgs {
            match msg {
                Message::Updates {
                    doc: d, version, ..
                }
                | Message::Snapshot {
                    doc: d, version, ..
                } if d == doc => {
                    vmax.merge(version);
                }
                _ => foreign = true,
            }
        }
        self.own.insert(
            doc.clone(),
            OwnLog {
                path: path.to_owned(),
                generation: header.generation,
                len: good,
                compacted_len: header_len + first_snapshot,
                snapshot_requested: None,
                vmax,
                foreign,
            },
        );
        for msg in msgs {
            self.deliver(msg);
        }
        Ok(())
    }

    /// The session says what it has. Re-deliver every document it is missing
    /// something of (e.g. a sublayer the app just added), read the folder again
    /// (not waiting for the poll interval), then answer with our own hello so a
    /// reset session knows what the folder has. The hello is queued after
    /// everything read, so the session learns what the folder has only once it
    /// has received all of it (`SyncSession::is_caught_up`).
    fn on_hello(&mut self, versions: Vec<(DocKey, VersionVector)>) -> Result<(), SyncError> {
        if !self.scanned {
            // The first scan delivers everything anyway.
            return Ok(());
        }
        let theirs: BTreeMap<DocKey, VersionVector> = versions.into_iter().collect();
        let missing: Vec<DocKey> = self
            .folder
            .iter()
            .filter(|(doc, v)| !theirs.get(*doc).is_some_and(|t| t.includes_vv(v)))
            .map(|(doc, _)| doc.clone())
            .collect();
        if let Some(file) = self.file.as_mut().filter(|_| !missing.is_empty()) {
            file.seen = None;
        }
        for doc in &missing {
            for src in self.sources.values_mut().filter(|s| &s.doc == doc) {
                src.generation = None;
                src.seen = None;
            }
            if let Some(own) = self.own.get(doc) {
                let path = own.path.clone();
                match read_all_records(&path) {
                    Ok(msgs) => {
                        for m in msgs {
                            self.deliver(m);
                        }
                    }
                    // Deleted underneath us (§4.7): the next append notices and
                    // asks for a full snapshot to rewrite it with.
                    Err(SyncError::Io { source, .. })
                        if source.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => self.note(Err(e)),
                }
            }
        }
        self.poll_now = false;
        self.last_poll = Some(Instant::now());
        self.check_folder()?;
        self.poll();
        self.inbox.push_back(self.hello());
        Ok(())
    }

    // ---- writing ----

    /// Append `record` (an update of `version`, [`record_of`](Self::record_of))
    /// to our log of `doc`; ask for a snapshot to compact with once the log
    /// grew enough.
    fn append(
        &mut self,
        doc: &DocKey,
        version: &VersionVector,
        record: &[u8],
    ) -> Result<(), SyncError> {
        if !self.put(doc, version, record)? {
            // The whole folder may have gone (a NAS share unmounted): then
            // fail the link now, as the next poll would. Asking our session
            // for a snapshot instead would only fail later, when that is
            // written (`write_fresh` does not create `updates/`).
            self.check_folder()?;
            // Our log vanished or was replaced (§4.7 took us for gone): get the
            // full state back in. The record alone is not written: it claims our
            // whole version, and a log holding only it would claim ops it lacks,
            // which nobody would send again and newcomers could not import. As
            // after a failed write, nothing is appended until our session's
            // snapshot rewrites the log, and the request is repeated (with
            // backoff) until one does, so a lost answer costs nothing either.
            self.stats.repairs += 1;
            self.fell_behind(doc, Repair::Soon);
            return Ok(());
        }
        self.stats.records_written += 1;
        self.folder.entry(doc.clone()).or_default().merge(version);
        let awaited = self.awaited.remove(doc);
        let own = self.own.get_mut(doc).expect("written");
        if awaited {
            // Most likely the edits our session sends right before its
            // answer (`awaited`).
            own.snapshot_requested = Some(own.len);
        }
        let threshold = self
            .config
            .compact_min_bytes
            .max(own.compacted_len.saturating_mul(self.config.compact_ratio));
        if own.len > threshold {
            self.request_snapshot(doc);
        }
        Ok(())
    }

    /// A write to our log for `doc` failed (or the log was deleted or replaced
    /// underneath us, see [`DirTransport::append`]). The session already counts
    /// those ops as written (it cannot tell), so its next update for `doc` starts
    /// after them. Appending that would leave a gap the folder never admits to: a
    /// record's version covers everything before it, and our `Hello` reports the
    /// union, so no session would send the lost ops again. Instead nothing more
    /// is written for `doc` until a snapshot replaces the whole log; ask the
    /// session for one (again after every failure, a failed rewrite included).
    /// If the session goes away before answering, the log still claims only what
    /// it holds, and the next session on the folder sends what is missing again
    /// (written if it fits in a log record, see [`Transport::close`]).
    /// Until the snapshot is written, [`not_written`](Self::not_written) lists
    /// `doc` as [`NotWritten::Rewriting`].
    ///
    /// `repair` says when the snapshot is asked for. A log that falls behind
    /// while its snapshot to compact with is known not to fit a log record
    /// (`unsplittable`) asks as for [`Repair::Large`], whatever made it fall
    /// behind: the snapshot to rewrite it with is no smaller.
    fn fell_behind(&mut self, doc: &DocKey, repair: Repair) {
        if self.newer.contains_key(doc) {
            // Nothing is written for it at all.
            return;
        }
        // The repair's snapshot, asked for at once, does what a deferred
        // compaction or takeover would.
        self.deferred.remove(doc);
        // A snapshot that fits came after all, and writing it failed: ask
        // again, as for any failed rewrite.
        if self.too_large.remove(doc).is_some() {
            self.notes_changed();
        }
        let now = Instant::now();
        match self.behind.get_mut(doc) {
            Some(b) => {
                // The rewrite failed too: ask again once the current delay
                // (doubled when the request went out) has passed since now.
                // Only failed reads and writes come here: a document that is
                // behind already gets no further update (`send` returns
                // early) nor snapshot that could be too large to write
                // (`snapshot_too_large` makes it `too_large`), so a `Large`
                // repair always starts a new entry below.
                debug_assert_eq!(repair, Repair::Soon);
                b.next_request = b.next_request.max(now + b.delay);
            }
            None => {
                let first = if repair != Repair::Soon || self.unsplittable.contains(doc) {
                    BEHIND_MAX_DELAY
                } else {
                    self.config
                        .poll_interval
                        .clamp(Duration::from_millis(100), BEHIND_MAX_DELAY)
                };
                self.behind.insert(
                    doc.clone(),
                    Behind {
                        next_request: now + first,
                        delay: first,
                    },
                );
                self.notes_changed();
                self.inbox
                    .push_back(Message::SnapshotRequest { doc: doc.clone() });
            }
        }
    }

    /// An update of `doc` from our session is `size` bytes, larger than a
    /// log record: it is not written (readers would stop at it, and its
    /// owner would cut it off as a torn tail). The session counts it as
    /// written all the same, so the log now lacks those edits, and only a
    /// snapshot could rewrite it. That snapshot holds the whole history,
    /// this update's ops included, so it is no smaller and does not fit
    /// either (spec 4.2). So none is asked for: `doc` is `too_large` at
    /// once, as a repair's snapshot that did not fit would make it. Nothing
    /// more is written for it on this link and `close` fails; a snapshot
    /// that fits after all (one already on its way) still rewrites the log.
    /// It used to ask for the repair's snapshot, which the session exported
    /// as a whole on the thread that owns the stage (seconds at 1 GiB, again
    /// on every new link) only for it not to fit. A snapshot answer
    /// expected right behind (`awaited`) is not waited for any more.
    /// Meanwhile the log still claims only what it holds.
    fn oversized(&mut self, doc: &DocKey, size: usize) {
        self.stats.oversized_updates += 1;
        self.awaited.remove(doc);
        self.deferred.remove(doc);
        self.unsplittable.remove(doc);
        self.too_large.insert(doc.clone(), size as u64);
        self.large_updates.insert(doc.clone());
        self.set_error(format!(
            "{}: an update of {size} bytes is larger than a log record ({} bytes), and so is \
             the snapshot that could rewrite the log: edits to this document are not written",
            self.log_path(doc).display(),
            self.record_limit()
        ));
    }

    /// A snapshot of `doc` from our session is `size` bytes, larger than a
    /// log record, and this build cannot split it into several records. It
    /// is not written, and this is no error either: an error ends a
    /// `ThreadedTransport`'s link, and the hub would reopen its project
    /// directory's link every 5 seconds, each time reading the whole
    /// directory and exporting this layer again.
    ///
    /// - It was to rewrite a log that lacks edits (`behind`, or `too_large`
    ///   already): the log cannot be repaired on this link. `doc` is
    ///   `too_large` from now on: no snapshot is asked for again, nothing
    ///   more is written for it, and `close` fails. A snapshot that fits
    ///   still rewrites the log. Unless the log lacks edits because a log
    ///   of a newer format replaced it (a newer build running as this
    ///   client where locks do not work): then `doc` is `newer`, as writing
    ///   a snapshot that fits would have found ([`write_fresh`]); nothing
    ///   else on this link looks at that file again.
    /// - Otherwise it was to compact the log or to take over a departed
    ///   client's log. If the folder holds everything the snapshot holds
    ///   (`version`), our log is intact: `doc` is `unsplittable`, its log
    ///   appended to as usual but neither compacted nor used to take over
    ///   another log on this link. If not, the snapshot carried edits the
    ///   session sent no other way, and it counts them as written: as after
    ///   a failed write, the log is rewritten from a snapshot
    ///   ([`fell_behind`](Self::fell_behind), asked for again only every
    ///   minute: [`Repair::Large`]), which is `too_large` in turn if it does
    ///   not fit either. Appending the next update instead would
    ///   leave a gap its version claims, which nobody would send again. A
    ///   `SyncSession` sends a document's unsent edits before it answers a
    ///   snapshot request, so this is only a safety net.
    ///
    /// `set_error` bumps `notes_seq` for the change of either set.
    ///
    /// [`write_fresh`]: Self::write_fresh
    fn snapshot_too_large(&mut self, doc: &DocKey, version: &VersionVector, size: usize) {
        let path = self.log_path(doc);
        let limit = self.record_limit();
        if self.behind.contains_key(doc) || self.too_large.contains_key(doc) {
            if let Ok(Header::Newer(version)) =
                File::open(&path).and_then(|mut f| read_header_kind(&mut f))
            {
                // Moves `doc` from `behind` or `too_large` to `refused`:
                // the edits sent since the log fell behind are in no file.
                self.found_newer(doc, &path, version);
                return;
            }
            self.behind.remove(doc);
            self.unsplittable.remove(doc);
            if self.too_large.insert(doc.clone(), size as u64).is_none() {
                self.large_updates.remove(doc);
            }
            self.set_error(format!(
                "{}: the log lacks edits, and the snapshot to rewrite it with ({size} bytes) is \
                 larger than a log record ({limit} bytes): edits to this document are not written",
                path.display()
            ));
        } else if !self.folder.get(doc).is_some_and(|f| f.includes_vv(version)) {
            self.set_error(format!(
                "{}: a snapshot of {size} bytes is larger than a log record ({limit} bytes), and \
                 it holds edits that are in no file: not written, the log is rewritten from a \
                 snapshot instead",
                path.display()
            ));
            self.fell_behind(doc, Repair::Large);
        } else {
            self.unsplittable.insert(doc.clone());
            self.set_error(format!(
                "{}: a snapshot of {size} bytes is larger than a log record ({limit} bytes): the \
                 log is not compacted and keeps growing with edits",
                path.display()
            ));
        }
    }

    /// A snapshot of `doc` was written: the log holds everything the session
    /// has again, so it is neither `behind` nor `too_large` any more, and it
    /// can be compacted.
    fn settled(&mut self, doc: &DocKey) {
        // Whatever snapshot was written, it did what a deferred one would.
        self.deferred.remove(doc);
        let behind = self.behind.remove(doc).is_some();
        let too_large = self.too_large.remove(doc).is_some();
        let unsplittable = self.unsplittable.remove(doc);
        if behind || too_large || unsplittable {
            self.notes_changed();
        }
    }

    /// Ask again for the snapshots of logs that are still behind (the answer may
    /// have been lost with a session that went away), with backoff. Checked on
    /// every `recv`, not only when the folder is polled (which may be rare with
    /// file events).
    fn rerequest_behind(&mut self) {
        let now = Instant::now();
        for (doc, b) in &mut self.behind {
            if now >= b.next_request {
                b.next_request = now + b.delay;
                b.delay = (b.delay * 2).min(BEHIND_MAX_DELAY);
                self.inbox
                    .push_back(Message::SnapshotRequest { doc: doc.clone() });
            }
        }
    }

    /// Ask our session for a snapshot to compact our log of `doc` with, unless
    /// we did and the log has not doubled since (see
    /// [`OwnLog::snapshot_requested`]; since the first update after asking,
    /// `awaited`), or its snapshot is too large to be written
    /// (`unsplittable`).
    fn request_snapshot(&mut self, doc: &DocKey) {
        if self.unsplittable.contains(doc) {
            return;
        }
        if let Some(own) = self.own.get_mut(doc)
            && own
                .snapshot_requested
                .is_none_or(|asked_at| own.len > asked_at.saturating_mul(2))
        {
            own.snapshot_requested = Some(own.len);
            let len = own.len;
            self.ask_for_snapshot(doc, len);
        }
    }

    /// Ask our session for a snapshot of `doc` to compact or take over with
    /// (the answer is expected right behind: `awaited`), or, if `size` (of
    /// the log it rewrites) is over [`DirConfig::defer_exports_over`] and
    /// the app is busy, once it is quiet ([`release_deferred`](Self::release_deferred)).
    fn ask_for_snapshot(&mut self, doc: &DocKey, size: u64) {
        if let Some(activity) = &self.config.activity
            && size > self.config.defer_exports_over
        {
            if !self.deferred.contains_key(doc) {
                self.deferred.insert(doc.clone(), activity.now());
                self.stats.exports_deferred += 1;
            }
            return;
        }
        self.awaited.insert(doc.clone());
        self.inbox
            .push_back(Message::SnapshotRequest { doc: doc.clone() });
    }

    /// Ask for the deferred snapshots ([`ask_for_snapshot`](Self::ask_for_snapshot))
    /// once the app was quiet long enough, or each one `max_export_delay`
    /// after it was wanted. Checked on every `recv`.
    fn release_deferred(&mut self) {
        // Only a transport with an activity defers.
        let Some(activity) = self
            .config
            .activity
            .as_ref()
            .filter(|_| !self.deferred.is_empty())
        else {
            return;
        };
        let now = activity.now();
        let quiet = activity.quiet_for(now);
        let due: Vec<DocKey> = self
            .deferred
            .iter()
            .filter(|(_, since)| {
                quiet >= self.config.quiet_before_export
                    || now.saturating_duration_since(**since) >= self.config.max_export_delay
            })
            .map(|(doc, _)| doc.clone())
            .collect();
        for doc in due {
            self.deferred.remove(&doc);
            self.awaited.insert(doc.clone());
            self.inbox.push_back(Message::SnapshotRequest { doc });
        }
    }

    /// Append `record` (of `version`) to our log of `doc`, or start the log with
    /// it if we have none. `Ok(false)`: our log vanished or was replaced
    /// underneath us, and nothing was written.
    fn put(
        &mut self,
        doc: &DocKey,
        version: &VersionVector,
        record: &[u8],
    ) -> Result<bool, SyncError> {
        self.read_back_own(doc)?;
        match self.own.get_mut(doc) {
            Some(own) => {
                let appended = append_checked(own, record)?;
                if appended {
                    own.vmax.merge(version);
                }
                Ok(appended)
            }
            None => self.write_fresh(doc, version, record).map(|()| true),
        }
    }

    /// Compaction: replace our log with one snapshot record (`record`, of
    /// `version`, [`record_of`](Self::record_of)).
    ///
    /// Only if the snapshot holds everything in the log: our own log may be all
    /// that holds some ops (edits nobody saved, or a departed client's log that
    /// was deleted because ours held it, §4.7), and a snapshot our session made
    /// before importing records of the log (it starts from the saved project)
    /// would lose them. Such a snapshot is appended instead: nothing is lost,
    /// and the next compaction is due only once the log grew by the ratio again.
    fn compact(
        &mut self,
        doc: &DocKey,
        version: &VersionVector,
        record: &[u8],
    ) -> Result<(), SyncError> {
        let written = self.read_back_own(doc).and_then(|()| {
            // No own log (none on disk either): nothing to cover. One with
            // records we cannot read is never replaced.
            let covers = self
                .own
                .get(doc)
                .is_none_or(|own| !own.foreign && version.includes_vv(&own.vmax));
            if covers {
                return self.write_fresh(doc, version, record).map(|()| true);
            }
            if self.put(doc, version, record)? {
                return Ok(false);
            }
            // The log was gone anyway: start it with the snapshot (which holds
            // exactly what it claims).
            self.write_fresh(doc, version, record).map(|()| true)
        });
        let replaced = match written {
            Ok(replaced) => replaced,
            Err(e) => {
                // Ask again once the log grows, not never again this session.
                if let Some(own) = self.own.get_mut(doc) {
                    own.snapshot_requested = None;
                }
                return Err(e);
            }
        };
        let own = self.own.get_mut(doc).expect("written");
        own.compacted_len = own.len;
        own.snapshot_requested = None;
        if replaced {
            self.stats.compactions += 1;
        } else {
            self.stats.snapshots_appended += 1;
        }
        self.stats.records_written += 1;
        self.folder.entry(doc.clone()).or_default().merge(version);
        Ok(())
    }

    /// Read back our log of `doc` left by an earlier session if we have not yet
    /// ([`adopt_own`](Self::adopt_own)), before anything is written to it. The
    /// first scan does that, but it may have missed the log (a listing that
    /// failed on a network hiccup), and the log may hold edits nobody saved and,
    /// since departed clients' logs are deleted in favour of it (§4.7), the only
    /// copy of their ops: replacing it unread would lose them. `Err` if it cannot
    /// be read; nothing is written then.
    fn read_back_own(&mut self, doc: &DocKey) -> Result<(), SyncError> {
        if self.own.contains_key(doc) || self.newer.contains_key(doc) {
            return Ok(());
        }
        let path = self.log_path(doc);
        match fs::symlink_metadata(&path) {
            Ok(_) => self.adopt_own(doc, &path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(SyncError::io(&path)(e)),
        }
    }

    /// Write a new log (new generation) holding `record` (of `version`), via a
    /// temporary file and a rename so readers never see a partial header.
    ///
    /// Never over a log of a newer format version (one that appeared since we
    /// read ours: a newer build running as this client where locks do not
    /// work): that fails, and nothing is written for `doc` from then on
    /// (`newer`; `send` returns no error for it, and `close` fails).
    fn write_fresh(
        &mut self,
        doc: &DocKey,
        version: &VersionVector,
        record: &[u8],
    ) -> Result<(), SyncError> {
        let path = self.log_path(doc);
        #[cfg(test)]
        seam::hit(seam::Point::FreshWrite, &path);
        match transient(&path, || File::open(&path)).and_then(|mut f| read_header_kind(&mut f)) {
            Ok(Header::Newer(v)) => {
                self.found_newer(doc, &path, v);
                // What we were to write is not written: `close` says so.
                self.refused.insert(doc.clone());
                return Err(SyncError::io(&path)(io::Error::other(NEWER_LOG)));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            // Cannot tell what is there: do not replace it.
            Err(e) => return Err(SyncError::io(&path)(e)),
        }
        let dir = self.make_doc_dir(doc)?;
        let generation = new_generation();
        let header = LogHeader {
            format: LOG_FORMAT.to_owned(),
            version: LOG_VERSION,
            doc: doc.as_str().to_owned(),
            client: self.client.as_str().to_owned(),
            generation: generation.clone(),
        };
        // Readers take headers up to `MAX_HEADER`; ours are a few hundred
        // bytes (document and client IDs are short).
        let mut bytes = encode_record(
            &serde_json::to_vec(&header).expect("header serializes"),
            MAX_HEADER,
        )
        .map_err(|e| SyncError::io(&path)(io::Error::other(format!("log header: {e}"))))?;
        bytes.extend_from_slice(record);
        let tmp = dir.join(format!("{}.tmp-{generation}", self.client));
        let write = || -> io::Result<()> {
            let mut f = File::create(&tmp)?;
            f.write_all(&bytes)?;
            bae_model::durable::sync_file(&f)?;
            drop(f);
            transient(&path, || fs::rename(&tmp, &path))
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&tmp);
            return Err(SyncError::io(&path)(e));
        }
        let started = self
            .own
            .insert(
                doc.clone(),
                OwnLog {
                    path,
                    generation,
                    len: bytes.len() as u64,
                    compacted_len: bytes.len() as u64,
                    snapshot_requested: None,
                    vmax: version.clone(),
                    foreign: false,
                },
            )
            .is_none();
        if started {
            self.announce_logs();
        }
        Ok(())
    }

    /// Start our log of `doc` before there is anything to write: that takes
    /// a second on a slow share, which the first edit would wait for. No
    /// error: that edit starts it then.
    fn start_log(&mut self, doc: &DocKey) {
        if self.folder.contains_key(doc)
            && !self.same_files.contains_key(doc)
            && !self.behind.contains_key(doc)
            && self.read_back_own(doc).is_ok()
            && !self.has_own_log(doc)
        {
            let _ = self.write_fresh(doc, &VersionVector::new(), &[]);
        }
    }

    /// We started a log: write our presence again at once, now naming it
    /// ([`write_presence`](Self::write_presence)), so the others read it
    /// without waiting for a directory listing to show it (#1222). Not
    /// before we wrote a presence (none to repeat), and no error: the next
    /// heartbeat writes it anyway.
    fn announce_logs(&mut self) {
        if let Some(live) = &self.live {
            live.announce(self.own.keys().cloned());
        }
        if let Some(msg) = self.presence_written.clone() {
            let _ = self.write_presence(&msg);
        }
    }

    /// Our log of `doc` at `path` is of format `version`, newer than this build
    /// reads: leave it alone and write nothing for `doc` (`newer`).
    fn found_newer(&mut self, doc: &DocKey, path: &Path, version: u64) {
        self.own.remove(doc);
        self.awaited.remove(doc);
        // Listed once, as newer (`set_error` below bumps `notes_seq`). A log
        // that lacked edits still does: the session sent them and they are in
        // no file, so `close` keeps failing (`refused`).
        if self.behind.remove(doc).is_some() | self.too_large.remove(doc).is_some() {
            self.refused.insert(doc.clone());
        }
        self.unsplittable.remove(doc);
        self.newer.insert(doc.clone(), version);
        self.set_error(format!(
            "{}: {NEWER_LOG} (log format {version}, this build reads up to {LOG_VERSION}); \
             it is left as it is and nothing is written for this document",
            path.display()
        ));
    }

    /// Whether nothing may be written for `doc` because our log of it is of a
    /// newer format (reading it back first if the first scan missed it). A log
    /// that cannot be read back is an error, handled like a failed write.
    fn refuse_newer(&mut self, doc: &DocKey) -> Result<bool, SyncError> {
        if let Err(e) = self.read_back_own(doc) {
            self.fell_behind(doc, Repair::Soon);
            return Err(e);
        }
        let Some(&version) = self.newer.get(doc) else {
            return Ok(false);
        };
        self.refused.insert(doc.clone());
        let path = self.log_path(doc);
        self.set_error(format!(
            "{}: {NEWER_LOG} (log format {version}, this build reads up to {LOG_VERSION}); \
             edits to this document are not written",
            path.display()
        ));
        Ok(true)
    }

    /// Whether we have a log of `doc`, or of a document whose name differs
    /// only in case or Unicode normalization form (spec 4.1): the same file
    /// where file names ignore those.
    fn has_own_log(&self, doc: &DocKey) -> bool {
        if self.own.contains_key(doc) || self.newer.contains_key(doc) {
            return true;
        }
        let key = file_key(doc);
        self.own
            .keys()
            .chain(self.newer.keys())
            .any(|d| file_key(d) == key)
    }

    /// `doc`'s log would be the same file as our log of another document:
    /// their names differ only in case or Unicode normalization form, which
    /// file names on macOS, Windows and most SMB shares ignore (spec 4.1).
    /// The document whose log came first keeps the file: writing `doc`'s would
    /// replace it, or put both documents in one log. `doc`'s edits are taken
    /// and not written (`same_files`, [`NotWritten::SameFiles`]). Checked on
    /// every file system: a folder copied to one that ignores case would
    /// lose one of them then.
    fn refuse_same_files(&mut self, doc: &DocKey) -> bool {
        if self.same_files.contains_key(doc) {
            return true;
        }
        let ours = |d: &DocKey| {
            self.own.contains_key(d)
                || self.newer.contains_key(d)
                || self.behind.contains_key(d)
                || self.too_large.contains_key(d)
        };
        if ours(doc) {
            return false;
        }
        let key = file_key(doc);
        let other = self
            .own
            .keys()
            .chain(self.newer.keys())
            .chain(self.behind.keys())
            .chain(self.too_large.keys())
            .find(|d| file_key(d) == key)
            .cloned();
        let Some(other) = other else {
            return false;
        };
        self.set_error(format!(
            "{}: {SAME_FILES} {other} {SAME_FILES_WHY}; edits to {doc} are not written",
            self.log_path(doc).display()
        ));
        self.same_files.insert(doc.clone(), other);
        true
    }

    // ---- cleanup of departed clients (§4.7) ----
    //
    // Every client ID that ever wrote (each app install, each agent process)
    // leaves `updates/<doc>/<client>.log` behind, and every poll stats all of
    // them. A pass every `cleanup_interval` deletes another client's log L (owner
    // X) only if all of these hold:
    //
    // 1. X is gone: none of X's logs nor `presence/X.presence` was modified for
    //    `inactive_after` (on the file server's clock, `server_now`), and X's
    //    lock `updates/X.lock` is free. We take that lock (without waiting) for
    //    the moment of the deletion, so X cannot start a session meanwhile; then
    //    L's length and time are checked once more.
    // 2. L is `complete` (every record understood), so `vmax(L)` bounds every op
    //    in it. A record we cannot decode might hold anything.
    // 3. Another log M (owner Y != X, our own included) starts with a full
    //    snapshot whose version `base(M)` includes `vmax(L)`: M holds everything
    //    L holds. M is checked on disk right before the deletion, not taken from
    //    the cache: its header (still the same generation, so still the same
    //    first record: an owner only appends to a generation; a rewritten log,
    //    e.g. of an owner that found its log vanished or corrupt, has a new one
    //    and may hold less) and whatever was appended since. Base snapshots
    //    (`sublayers/*.loro`, `history.loro`) are never used: `Project::save` of
    //    a client that is behind can overwrite them.
    // 4. If L could in turn replace M (base(L) includes vmax(M), so by (3) both
    //    hold exactly the same), only the one with the smaller client ID goes:
    //    X < Y.
    //
    // Why several cleaners cannot lose data between them: follow each deleted
    // log to the container it was deleted for. Ops move up that chain, ops(L) ⊆
    // vmax(L) ⊆ base(M) ⊆ ops(M) ⊆ vmax(M) ⊆ base(N) ..., and the chain cannot
    // go round in a cycle, so it ends at a log that survives. A cycle L1 → L2 →
    // ... → L1 would need vmax(L1) ⊆ base(L2) ⊆ vmax(L2) ⊆ ... ⊆ vmax(L1): all
    // equal, every log a container of the one before it, so (4) would need
    // X1 < X2 < ... < X1. So the order is only needed in that equal case: with
    // different versions, (3) already lets only the smaller log go, and a log
    // that is not self-contained can never be a container. (Only logs unchanged
    // for days get deleted, so cleaners running at the same time see the same
    // summaries of them. A container that is still written to only grows: its
    // owner appends to it, and replaces it only with a snapshot whose version
    // includes everything in it (`compact`). The only other rewrite is of a log
    // that vanished or was replaced, which no longer is that container.)

    fn maybe_cleanup(&mut self) {
        // A read-only client writes nothing: no probe of the server's clock, no
        // deletion, no snapshot to absorb a departed log (it has no log of its
        // own to take one over with).
        if self.is_read_only() {
            return;
        }
        let Some(after) = self.config.inactive_after else {
            return;
        };
        let mut pass = match self.pass.take() {
            Some(pass) => pass,
            None => {
                let now = Instant::now();
                if self.last_cleanup.is_some_and(|t| {
                    now.saturating_duration_since(t) < self.config.cleanup_interval
                }) {
                    return;
                }
                self.last_cleanup = Some(now);
                self.stats.cleanups += 1;
                match self.start_cleanup(after) {
                    Some(pass) => pass,
                    None => return,
                }
            }
        };
        self.stats.cleanup_slices += 1;
        let mut budget = Budget::new(self.config.cleanup_budget);
        if self.run_cleanup(&mut pass, &mut budget) {
            self.finish_cleanup(pass);
        } else {
            self.pass = Some(pass);
        }
    }

    /// The start of a cleanup pass: list the files, delete leftover temporary
    /// files, and find the documents with logs of departed clients. `None` (no
    /// pass) if the file server's clock cannot be read. File-system errors only
    /// skip the file in question (and end up in `last_error`); the transport
    /// keeps working.
    fn start_cleanup(&mut self, after: Duration) -> Option<CleanupPass> {
        let now = self.server_now()?;
        // Logs by document, lock files, and how long each client has been idle
        // (the youngest of its logs and presence file). Clients are told apart
        // by `owner_key`, ignoring case.
        let mut logs: BTreeMap<DocKey, Vec<(String, PathBuf)>> = BTreeMap::new();
        let mut pass = CleanupPass {
            now,
            after,
            us: owner_key(self.client.as_str()),
            docs: VecDeque::new(),
            locks: Vec::new(),
            idle: BTreeMap::new(),
            left: BTreeMap::new(),
            absorbed: 0,
        };
        let mut files = Vec::new();
        walk_files(&self.root.join(UPDATES), String::new(), 0, &mut files);
        for (rel, name, path) in files {
            if name.contains(TMP_MARK) {
                self.remove_stale_file(&path, now, after);
                continue;
            }
            let (Some(stem), Some(ext)) = (
                path.file_stem().and_then(|s| s.to_str()).map(str::to_owned),
                path.extension().and_then(|e| e.to_str()),
            ) else {
                continue;
            };
            if rel.is_empty() {
                if ext == LOCK_EXT {
                    pass.locks.push((stem, path));
                }
            } else if ext == LOG_EXT
                && let Ok(doc) = DocKey::parse(&rel)
                && let Some(age) = file_age(&path, now)
            {
                note_idle(&mut pass.idle, &stem, age);
                logs.entry(doc).or_default().push((stem, path));
            }
        }
        if let Ok(entries) = fs::read_dir(self.root.join(PRESENCE)) {
            let suffix = format!(".{PRESENCE_EXT}");
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.contains(TMP_MARK) {
                    self.remove_stale_file(&path, now, after);
                } else if let Some(owner) = name.strip_suffix(&suffix)
                    && let Some(age) = file_age(&path, now)
                {
                    note_idle(&mut pass.idle, owner, age);
                }
            }
        }
        let all: BTreeSet<&PathBuf> = logs.values().flatten().map(|(_, p)| p).collect();
        self.summaries.retain(|p, _| all.contains(p));
        for (owner, _) in logs.values().flatten() {
            *pass.left.entry(owner_key(owner)).or_default() += 1;
        }
        pass.docs = logs
            .into_iter()
            .filter(|(_, entries)| entries.iter().any(|(owner, _)| pass.gone(owner)))
            .collect();
        Some(pass)
    }

    /// Work on `pass` until it is done (`true`) or `budget` is spent; then it
    /// goes on where it stopped at the next poll. A document whose logs were not
    /// all read yet is taken up again from its start: what was read is in the
    /// summaries, so only the rest is read.
    fn run_cleanup(&mut self, pass: &mut CleanupPass, budget: &mut Budget) -> bool {
        while let Some((doc, entries)) = pass.docs.pop_front() {
            if budget.spent() {
                pass.docs.push_front((doc, entries));
                return false;
            }
            match self.cleanup_doc(&doc, &entries, pass, budget) {
                Some(removed) => {
                    budget.worked = true;
                    for owner in removed {
                        if let Some(n) = pass.left.get_mut(&owner_key(&owner)) {
                            *n -= 1;
                        }
                    }
                }
                None => {
                    pass.docs.push_front((doc, entries));
                    return false;
                }
            }
        }
        true
    }

    /// The end of a cleanup pass: lock files of departed clients without logs,
    /// only while we hold the lock, so no session of theirs runs. One that
    /// opened the file just before we delete it finds it gone once it gets the
    /// lock, and takes a new one (`lock_client`).
    fn finish_cleanup(&mut self, pass: CleanupPass) {
        let (now, after) = (pass.now, pass.after);
        for (owner, path) in &pass.locks {
            if !pass.gone(owner)
                || pass.left.get(&owner_key(owner)).is_some_and(|&n| n > 0)
                || file_age(path, now).is_none_or(|age| age <= after)
            {
                continue;
            }
            if let OwnerLock::Held(guard) = self.lock_owner(owner) {
                match fs::remove_file(path) {
                    Ok(()) => self.stats.stale_files_removed += 1,
                    Err(e) => self.note_cleanup_error(path, e),
                }
                drop(guard);
            }
        }
    }

    /// The part of a cleanup pass for `doc`, whose logs are `entries` (owner,
    /// path). Returns the owners whose log was deleted; `None` if `budget` ran
    /// out before every log needed was read (nothing was deleted then).
    fn cleanup_doc(
        &mut self,
        doc: &DocKey,
        entries: &[(String, PathBuf)],
        pass: &mut CleanupPass,
        budget: &mut Budget,
    ) -> Option<Vec<String>> {
        let (now, after) = (pass.now, pass.after);
        // A deleted branch's (forgotten): nothing to take over, the departed
        // owners' logs go as they are.
        if self.forgotten.contains(doc) {
            let mut removed = Vec::new();
            for (owner, path) in entries.iter().filter(|(owner, _)| pass.gone(owner)) {
                let Ok(meta) = fs::metadata(path) else {
                    continue;
                };
                let stamp = (meta.len(), meta.modified().ok());
                if self.delete_departed_log(owner, path, stamp, now, after) {
                    removed.push(owner.clone());
                }
            }
            return Some(removed);
        }
        // The departed owners' logs first: unless one of them could go, the
        // others need not be read at all.
        let (departed, others): (Vec<_>, Vec<_>) =
            entries.iter().partition(|(owner, _)| pass.gone(owner));
        let mut logs: Vec<(String, PathBuf, LogSummary)> = Vec::new();
        for (owner, path) in departed {
            if let Some(summary) = self.whole_summary(doc, path, budget)? {
                logs.push((owner.clone(), path.clone(), summary));
            }
        }
        if !logs.iter().any(|(.., l)| l.complete) {
            return Some(Vec::new());
        }
        for (owner, path) in others {
            if let Some(summary) = self.whole_summary(doc, path, budget)? {
                logs.push((owner.clone(), path.clone(), summary));
            }
        }
        let mut deleted = vec![false; logs.len()];
        let mut removed = Vec::new();
        for i in 0..logs.len() {
            let (x, l_path, l) = logs[i].clone();
            if !pass.gone(&x) || !l.complete {
                continue;
            }
            let containers: Vec<usize> = (0..logs.len())
                .filter(|&j| {
                    !deleted[j] && logs[j].0 != x && may_replace(&logs[j].2, &logs[j].0, &l, &x)
                })
                .collect();
            if containers.is_empty() {
                let ours = logs
                    .iter()
                    .zip(&deleted)
                    .find(|((owner, ..), del)| !**del && owner == self.client.as_str())
                    .map(|((.., summary), _)| summary.clone());
                self.maybe_absorb(doc, &l.vmax, l.stamp.0, ours.as_ref(), pass);
                continue;
            }
            // The first container that still holds L on disk (rule 3): one that
            // changed while being read, or no longer holds it, makes way for the
            // next. Each check reads its header and what was appended since the
            // last read, not the whole log.
            for j in containers {
                let m_path = logs[j].1.clone();
                #[cfg(test)]
                seam::hit(seam::Point::ContainerCheck, &m_path);
                let Some(fresh) = self.summary(doc, &m_path, true) else {
                    continue;
                };
                let holds = may_replace(&fresh, &logs[j].0, &l, &x);
                logs[j].2 = fresh;
                if holds {
                    if self.delete_departed_log(&x, &l_path, l.stamp, now, after) {
                        deleted[i] = true;
                        removed.push(x.clone());
                    }
                    break;
                }
            }
        }
        Some(removed)
    }

    /// Delete the departed client `owner`'s log at `path` (summarized at `stamp`)
    /// if it is still unchanged and `owner` still looks gone at `now`.
    fn delete_departed_log(
        &mut self,
        owner: &str,
        path: &Path,
        stamp: (u64, Option<SystemTime>),
        now: SystemTime,
        after: Duration,
    ) -> bool {
        let log_idle = stamp
            .1
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > after);
        let presence = self
            .root
            .join(PRESENCE)
            .join(format!("{owner}.{PRESENCE_EXT}"));
        if !log_idle || file_age(&presence, now).is_some_and(|age| age <= after) {
            return false;
        }
        // Held until the log is gone: a running owner holds its lock all session,
        // and a starting one waits for us (`lock_client`), so only the last look
        // and the unlink happen while we hold it. An owner that ran and quit
        // since the checks above either wrote to the log (the last look sees it)
        // or left it as it was (still held by its container).
        let guard = match self.lock_owner(owner) {
            OwnerLock::Busy => return false,
            OwnerLock::Held(f) => Some(f),
            OwnerLock::Unknown => None,
        };
        // The last look at the log, right before unlinking it: through a new
        // handle, because opening revalidates cached attributes (NFS
        // close-to-open), where a bare stat may be answered from a cache.
        let unchanged = File::open(path)
            .and_then(|f| f.metadata())
            .is_ok_and(|m| (m.len(), m.modified().ok()) == stamp);
        if !unchanged {
            return false;
        }
        let removed = fs::remove_file(path);
        drop(guard);
        match removed {
            Ok(()) => self.stats.logs_removed += 1,
            // Another cleaner was quicker.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                self.note_cleanup_error(path, e);
                return false;
            }
        }
        self.sources.remove(path);
        self.summaries.remove(path);
        true
    }

    /// Take over a departed client's log that no other log holds: ask our
    /// session for a snapshot of `doc`, so our own log starts with one that holds
    /// `vmax` (if our session has all of it) and a later pass can delete the
    /// departed log. Asked again only once the folder has changed, so a request
    /// that cannot help (our session lacks some of it, or does not have `doc`
    /// at all and never answers) is not repeated every pass; nothing waits for
    /// the answer. The answer replaces our log only if it holds everything in it
    /// (`compact`). At most `absorb_per_pass` documents per pass: the session
    /// answers all requests of one pump at once, each a whole snapshot exported
    /// on the thread that owns the stage. The others are asked for in later
    /// passes.
    fn maybe_absorb(
        &mut self,
        doc: &DocKey,
        vmax: &VersionVector,
        departed_len: u64,
        ours: Option<&LogSummary>,
        pass: &mut CleanupPass,
    ) {
        // Our log of a newer format cannot take anything over, nor can one
        // whose snapshot is larger than a log record (`unsplittable`,
        // `too_large`): asking again would export it again for nothing.
        // One being rewritten (`behind`) waits for the repair's snapshot,
        // already asked for (or right behind): it holds
        // everything our session has, so it takes the departed log over
        // just as well, and asking now would have the session export a
        // whole snapshot a second time (it may be one larger than a record:
        // `Repair::Large`). `absorbed` is left as it is, so a later pass
        // still asks if the repair did not take it over.
        if !self.config.absorb_departed
            || self.newer.contains_key(doc)
            || self.unsplittable.contains(doc)
            || self.too_large.contains_key(doc)
            || self.behind.contains_key(doc)
        {
            return;
        }
        // Our log already holds it and only rule 4 stands in the way (the departed
        // log holds the same and has a larger ID): a new snapshot would be the
        // same until someone edits, and then the edit itself unblocks it.
        if ours
            .and_then(|s| s.base.as_ref())
            .is_some_and(|base| base.includes_vv(vmax))
        {
            return;
        }
        let folder = self.folder.get(doc).cloned().unwrap_or_default();
        if self.absorbed.get(doc) == Some(&folder) {
            return;
        }
        if pass.absorbed >= self.config.absorb_per_pass {
            return;
        }
        pass.absorbed += 1;
        self.absorbed.insert(doc.clone(), folder);
        self.stats.absorb_requests += 1;
        let size = self.own.get(doc).map_or(0, |own| own.len).max(departed_len);
        self.ask_for_snapshot(doc, size);
    }

    /// [`summary`](Self::summary) read to the end of the log, a chunk at a time
    /// (`SUMMARY_CHUNK`); `None` if `budget` ran out first (what was read is
    /// kept: the next call goes on from there).
    fn whole_summary(
        &mut self,
        doc: &DocKey,
        path: &Path,
        budget: &mut Budget,
    ) -> Option<Option<LogSummary>> {
        // Where the last read stopped: a read that gets no further ends it
        // (`summarize_log` already does; this only makes sure no log can keep
        // a pass going forever).
        let mut last = None;
        loop {
            if budget.spent() {
                return None;
            }
            let reads = self.stats.cleanup_reads;
            let summary = self.summary(doc, path, false);
            if self.stats.cleanup_reads > reads {
                budget.worked = true;
            }
            match summary {
                Some(s) if s.partial && last != Some(s.end) => last = Some(s.end),
                other => return Some(other),
            }
        }
    }

    /// Summary of the log of `doc` at `path`: from the cache while its length
    /// and time are unchanged (unless `fresh`), otherwise from disk, reading only
    /// what follows the cached part if the log is still the same generation, and
    /// at most `SUMMARY_CHUNK` of it (then the summary is `partial`).
    fn summary(&mut self, doc: &DocKey, path: &Path, fresh: bool) -> Option<LogSummary> {
        if !fresh && let Some(cached) = self.summaries.get(path) {
            let stamp = match fs::metadata(path) {
                Ok(m) => (m.len(), m.modified().ok()),
                Err(e) => {
                    self.note_cleanup_error(path, e);
                    return None;
                }
            };
            if stamp.1.is_some() && !cached.partial && cached.stamp == stamp {
                return Some(cached.clone());
            }
        }
        self.stats.cleanup_reads += 1;
        match summarize_log(path, doc, self.summaries.get(path), SUMMARY_CHUNK) {
            Ok(Some(summary)) => {
                self.summaries.insert(path.to_owned(), summary.clone());
                Some(summary)
            }
            Ok(None) => None,
            Err(e) => {
                self.note_cleanup_error(path, e);
                None
            }
        }
    }

    /// Best-effort check whether `owner` runs a session: try to take its lock.
    ///
    /// A shared lock on a read-only handle: it conflicts with the owner's
    /// exclusive lock both ways (`flock`, NFS's emulation of it with POSIX
    /// locks, `LockFileEx`), so a running owner shows as busy and a starting one
    /// waits for us, and it needs only read access to another user's lock file
    /// (on NFS an exclusive lock needs a writable handle, a shared one a readable
    /// one; lock files are typically not writable by other users).
    fn lock_owner(&mut self, owner: &str) -> OwnerLock {
        let path = self.root.join(UPDATES).join(format!("{owner}.{LOCK_EXT}"));
        let file = match File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return OwnerLock::Unknown,
            // Cannot tell: assume it is running, and say why nothing is deleted.
            Err(e) => {
                self.note_cleanup_error(&path, e);
                return OwnerLock::Busy;
            }
        };
        match file.try_lock_shared() {
            Ok(()) => OwnerLock::Held(file),
            Err(fs::TryLockError::WouldBlock) => OwnerLock::Busy,
            Err(fs::TryLockError::Error(_)) => OwnerLock::Unknown,
        }
    }

    /// "Now" for measuring how old files are: the time the file server stamps on
    /// a file we write now, or our own clock if that is earlier. A cleaner whose
    /// clock is days ahead (a restored VM, a dead clock battery) then neither
    /// takes everyone for gone nor deletes temporary files still being written;
    /// the earlier of the two only ever makes files look younger, so a server
    /// that stamps odd times cannot make anything look older either. `None` (no
    /// pass) if the probe cannot be written.
    fn server_now(&mut self) -> Option<SystemTime> {
        let path =
            self.root
                .join(UPDATES)
                .join(format!("{}{TMP_MARK}{}", self.client, new_generation()));
        let probe = || -> io::Result<SystemTime> {
            fs::write(&path, b"clock")?;
            fs::metadata(&path)?.modified()
        };
        let now = probe();
        let _ = fs::remove_file(&path);
        match now {
            Ok(t) => {
                let t = t.min(local_now());
                self.server_clock = Some((Instant::now(), t));
                Some(t)
            }
            Err(e) => {
                self.note_cleanup_error(&path, e);
                None
            }
        }
    }

    /// [`server_now`](Self::server_now), from a reading at most
    /// `SERVER_CLOCK_REUSE` old (plus the time since; never later than our own
    /// clock).
    fn server_now_cached(&mut self) -> Option<SystemTime> {
        if let Some((at, t)) = self.server_clock {
            let since = at.elapsed();
            if since < SERVER_CLOCK_REUSE {
                return Some((t + since).min(local_now()));
            }
        }
        self.server_now()
    }

    /// Delete a leftover temporary file of a crashed writer.
    fn remove_stale_file(&mut self, path: &Path, now: SystemTime, after: Duration) {
        if file_age(path, now).is_some_and(|age| age > after) {
            match fs::remove_file(path) {
                Ok(()) => self.stats.stale_files_removed += 1,
                Err(e) => self.note_cleanup_error(path, e),
            }
        }
    }

    /// Cleanup problems are reported like poll problems; a file that vanished
    /// meanwhile (another cleaner, its owner compacting) is not a problem.
    fn note_cleanup_error(&mut self, path: &Path, e: io::Error) {
        if e.kind() != io::ErrorKind::NotFound {
            self.set_error(format!("cleanup {}: {e}", path.display()));
        }
    }
}

impl Transport for DirTransport {
    fn notes(&self) -> LinkNotes {
        LinkNotes {
            last_error: self.last_error.clone(),
            not_written: self.not_written(),
            updates_too_large: (self.large_updates.iter())
                .filter(|doc| self.too_large.contains_key(*doc))
                .cloned()
                .collect(),
            not_compacted: self.not_compacted(),
            unread: self.unread.iter().cloned().collect(),
            file: self
                .file
                .as_ref()
                .map(|f| f.notes.clone())
                .unwrap_or_default(),
        }
    }

    fn notes_seq(&self) -> u64 {
        self.notes_seq
    }

    fn set_held_docs(&mut self, docs: &BTreeSet<DocKey>) {
        self.held = Some(docs.clone());
    }

    /// Drop everything kept for `doc`, delete our log of it (not one of a
    /// newer format, nor anything when opened read-only) and read the
    /// others' no more: a deleted branch's documents leave the folder as
    /// each client that wrote them notices, and the cleanup (§4.7) deletes
    /// those of departed clients without a takeover (spec 5.7).
    fn forget(&mut self, doc: &DocKey) {
        if !self.forgotten.insert(doc.clone()) {
            return;
        }
        let newer = self.newer.contains_key(doc);
        // Its log path is another document's log: not ours to delete.
        let shared = self.same_files.remove(doc).is_some();
        self.own.remove(doc);
        self.behind.remove(doc);
        self.too_large.remove(doc);
        self.unsplittable.remove(doc);
        self.awaited.remove(doc);
        self.deferred.remove(doc);
        self.refused.remove(doc);
        self.absorbed.remove(doc);
        self.folder.remove(doc);
        self.sources.retain(|_, src| src.doc != *doc);
        self.notes_changed();
        if self.is_read_only() || newer || shared {
            return;
        }
        let path = self.log_path(doc);
        match fs::remove_file(&path) {
            Ok(()) => {
                // Its folders, once empty (others' logs keep them).
                let mut dir = path.parent();
                while let Some(d) = dir.filter(|d| *d != self.root.join(UPDATES)) {
                    if fs::remove_dir(d).is_err() {
                        break;
                    }
                    dir = d.parent();
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => self.note_cleanup_error(&path, e),
        }
    }

    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        if self.is_read_only() {
            return match &msg {
                Message::Hello { versions, .. } => self.on_hello(versions.clone()),
                Message::Updates { doc, .. } | Message::Snapshot { doc, .. } => {
                    Err(SyncError::io(&self.log_path(doc))(io::Error::new(
                        io::ErrorKind::ReadOnlyFilesystem,
                        "the shared folder is open read-only",
                    )))
                }
                Message::SnapshotRequest { .. } | Message::Presence { .. } => Ok(()),
            };
        }
        match &msg {
            Message::Hello { versions, .. } => {
                if self.live.is_some() {
                    let docs = versions.iter().map(|(doc, _)| doc);
                    let layers = docs.filter(|d| matches!(d, DocKey::Sublayer(_)));
                    self.to_start = layers.take(STARTED_LOGS).cloned().collect();
                }
                self.on_hello(versions.clone())
            }
            Message::Updates { doc, version, .. } => {
                let doc = doc.clone();
                if self.behind.contains_key(&doc) || self.too_large.contains_key(&doc) {
                    // `behind`: the snapshot we asked for covers this too.
                    // `too_large`: the log has a gap no snapshot on this link
                    // fills, and a delta after it would claim ops it lacks.
                    return Ok(());
                }
                if self.refuse_newer(&doc)? || self.refuse_same_files(&doc) {
                    return Ok(());
                }
                let record = match self.record_of(&msg) {
                    Ok(record) => record,
                    // Only ops our log holds already (it is not behind
                    // here): a session sends again, together, what it sent
                    // before the folder's answer to its `Hello` came (the
                    // folder as it was before those writes). Nothing is
                    // missing, so there is nothing to rewrite.
                    Err(_)
                        if self
                            .own
                            .get(&doc)
                            .is_some_and(|own| own.vmax.includes_vv(version)) =>
                    {
                        return Ok(());
                    }
                    Err(size) => {
                        self.oversized(&doc, size);
                        return Ok(());
                    }
                };
                let r = self.append(&doc, &version.clone(), &record);
                if r.is_ok()
                    && !self.behind.contains_key(&doc)
                    && let Some(live) = &mut self.live
                {
                    live.wrote(record);
                }
                if r.is_err() {
                    if self.newer.contains_key(&doc) {
                        // See the same below.
                        return Ok(());
                    }
                    self.fell_behind(&doc, Repair::Soon);
                }
                r
            }
            Message::Snapshot { doc, version, .. } => {
                let doc = doc.clone();
                self.awaited.remove(&doc);
                if self.refuse_newer(&doc)? || self.refuse_same_files(&doc) {
                    return Ok(());
                }
                let record = match self.record_of(&msg) {
                    Ok(record) => record,
                    Err(size) => {
                        self.snapshot_too_large(&doc, version, size);
                        return Ok(());
                    }
                };
                let r = self.compact(&doc, &version.clone(), &record);
                if r.is_ok() {
                    self.settled(&doc);
                } else if self.newer.contains_key(&doc) {
                    // The write found a log of a newer format in our log's
                    // place ([`write_fresh`](Self::write_fresh)): from now
                    // on nothing is written for `doc`, as when one is found
                    // before writing (`refuse_newer`). No read or write
                    // failed, so no error either (one ends a
                    // `ThreadedTransport`'s link, and its `close` would
                    // return it rather than the not-written error `close`
                    // returns here, see `refused`).
                    return Ok(());
                } else {
                    self.fell_behind(&doc, Repair::Soon);
                }
                r
            }
            Message::SnapshotRequest { .. } => Ok(()),
            Message::Presence { .. } => self.write_presence(&msg),
        }
    }

    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        for owner in self.live.iter().flat_map(live::Live::dragging) {
            self.follow_logs(&owner);
        }
        if self.inbox.is_empty() {
            let now = Instant::now();
            // During continuous writes, give priority to the next append.
            // Existing peers are followed independently. Still run a full
            // discovery/repair scan at least every few seconds.
            let writing = self.live.as_ref().is_some_and(|l| l.busy(now));
            // Nor often while the edits of everyone here come with their
            // live files: a scan then only repairs. Who comes is seen by
            // their heartbeat, looked at as often as ever.
            let every = self.config.poll_interval;
            let followed = self.live.is_some()
                && !self.here.is_empty()
                && self.here.values().all(|live| *live);
            let interval = if writing {
                every.max(Duration::from_secs(4))
            } else if followed {
                every * 4
            } else {
                every
            };
            // A scan takes a second and more on a slow share, and what is sent
            // meanwhile waits for it. While we drag, scan rarely, so that the
            // value we let go of goes out at once; what woke us is read then.
            let since = |t| now.saturating_duration_since(t);
            let hold = self.live.as_ref().is_some_and(|l| l.drags(now))
                && self.last_poll.is_some_and(|t| since(t) < WHILE_DRAGGING);
            let look = !hold && !writing && self.last_look.is_none_or(|t| since(t) >= every);
            // What somebody wrote is with their live file already.
            let heard =
                self.heard.load(Ordering::Relaxed) && (self.live.is_none() || look && !followed);
            let due = !hold
                && (std::mem::take(&mut self.poll_now)
                    | self.wake.swap(false, Ordering::Relaxed)
                    | heard
                    | self.reread_at.is_some_and(|t| now >= t)
                    | self.last_poll.is_none_or(|t| since(t) >= interval));
            if due {
                self.heard.store(false, Ordering::Relaxed);
                self.last_poll = Some(now);
                self.last_look = Some(now);
                self.check_folder()?;
                self.poll();
            } else if look && self.live.is_some() {
                self.heard.store(false, Ordering::Relaxed);
                self.last_look = Some(now);
                self.check_folder()?;
                self.poll_presence();
            }
            self.rerequest_behind();
            self.release_deferred();
            if !due
                && self.scanned
                && let Some(doc) = self.to_start.pop()
            {
                self.start_log(&doc);
            }
        }
        Ok(self.inbox.pop_front())
    }

    /// Writes happen in `send`; what can still be missing is a log that fell
    /// behind (a write failed, the log was deleted underneath us, or a
    /// snapshot too large to write held edits in no file) and was not
    /// rewritten yet, or cannot be on this link because the snapshot to
    /// rewrite it with is larger than a log record (or would be: it holds an
    /// update that was): the edits since are in no file. A new link starts
    /// over: the next session on the folder sends them again if the
    /// documents still hold them, as one update from what the folder holds
    /// (see [`DirTransport::fell_behind`]), and they are written if that
    /// update fits in a log record, or else the snapshot it asks for then
    /// does. After a failed write, or a log deleted while other logs hold
    /// the rest, the update is usually small. After an update larger than a
    /// log record it holds that update again, so the next link usually ends
    /// `too_large` as well, at once. Likewise edits to a
    /// document whose log is of a newer format were not written (a newer
    /// build writes them). These errors are [`SyncError::not_written`]'s,
    /// for one such log: the first document by key still being rewritten,
    /// else too large, else of a newer format. A write that failed was
    /// returned by its `send`.
    ///
    /// Once the session said which documents it still holds
    /// ([`Transport::set_held_docs`]), only theirs count: the unwritten
    /// edits of a deleted branch or of a sublayer removed from the stack
    /// are given up, as the session no longer has them to rewrite the log
    /// with. The error names the first such log of a held document.
    fn close(&mut self) -> Result<(), SyncError> {
        let held = |doc: &DocKey| self.held.as_ref().is_none_or(|h| h.contains(doc));
        if let Some(doc) = self.behind.keys().find(|d| held(d)) {
            return Err(SyncError::not_written(
                self.log_path(doc),
                "the log lacks edits (a write failed, it was deleted underneath us, or a snapshot \
                 was larger than a log record) and was not rewritten yet",
            ));
        }
        if let Some((doc, size)) = self.too_large.iter().find(|(d, _)| held(d)) {
            return Err(SyncError::not_written(
                self.log_path(doc),
                format!(
                    "the log lacks edits, and the snapshot to rewrite it with (at least {size} \
                     bytes) is larger than a log record ({} bytes): edits to this document were \
                     not written",
                    self.record_limit()
                ),
            ));
        }
        if let Some((doc, other)) = self.same_files.iter().find(|(d, _)| held(d)) {
            return Err(SyncError::not_written(
                self.log_path(doc),
                format!(
                    "{SAME_FILES} {other} {SAME_FILES_WHY}: edits to this document were not written"
                ),
            ));
        }
        if let Some(doc) = self.refused.iter().find(|d| held(d)) {
            return Err(SyncError::not_written(
                self.log_path(doc),
                format!("{NEWER_LOG}: edits to this document were not written"),
            ));
        }
        Ok(())
    }
}

/// Append `record` if the file is exactly as we left it (cutting off our own torn
/// write first). `false`: the log is gone or was replaced and must be rewritten.
fn append_checked(own: &mut OwnLog, record: &[u8]) -> Result<bool, SyncError> {
    let path = own.path.clone();
    let actual = match transient(&path, || fs::metadata(&path)) {
        // Something other than a file in the log's place is an error, not a log
        // that was cut short: a directory's length means nothing (0 on Windows,
        // 64 plus 32 per entry on APFS, 4096 on ext4), so comparing it with
        // ours below would tell a different story on each file system.
        Ok(m) if !m.is_file() => {
            return Err(SyncError::io(&path)(io::Error::other("not a regular file")));
        }
        Ok(m) => m.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(SyncError::io(&path)(e)),
    };
    if actual < own.len {
        return Ok(false);
    }
    let mut f = match transient(&path, || {
        OpenOptions::new().read(true).append(true).open(&path)
    }) {
        Ok(f) => f,
        // Deleted since the check above (by a cleanup pass that took us for gone).
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(SyncError::io(&path)(e)),
    };
    if actual > own.len {
        let same = read_header(&mut f)
            .map_err(SyncError::io(&path))?
            .is_some_and(|(h, _)| h.generation == own.generation);
        if !same {
            return Ok(false);
        }
        // Cut through a handle of its own: on Windows an append handle lacks
        // FILE_WRITE_DATA, which setting the end of the file needs, so
        // `f.set_len` fails there with access denied. `f` then appends at the new
        // end of the file.
        transient(&path, || OpenOptions::new().write(true).open(&path))
            .and_then(|w| w.set_len(own.len))
            .map_err(SyncError::io(&path))?;
    }
    #[cfg(test)]
    seam::hit(seam::Point::AppendOpened, &path);
    // No fsync per append: closing the file hands the data to the SMB server, a
    // torn tail after a crash is cut off on the next start, and the edits are
    // still in the session's documents. Rewrites (compaction) are synced because
    // a rename must never expose a file whose data is not on disk.
    f.write_all(record).map_err(SyncError::io(&path))?;
    drop(f);
    // Defence in depth against a cleanup pass elsewhere (§4.7) that took us for
    // gone and deleted the log between the length check above and the write: on
    // POSIX the record then went to an unlinked file nobody will ever read, while
    // we would count it as written. So check that the path still has our bytes;
    // if not, the caller asks for a full snapshot to rewrite the log with, as
    // for any repair. What remains is a cleaner that unlinks the log after this
    // check, with our open, write, close and check all inside its own window
    // between its last look at the log (through a new handle) and the unlink,
    // a few round trips. The cleaner only gets that far if for `inactive_after`
    // (days, on the server's clock) we wrote nothing and sent no heartbeat and
    // it could take our lock, which we hold all session; and even then our next
    // append finds the log missing and repairs it with a full snapshot, so only
    // a last append before quitting without saving could be lost. That is
    // acceptable. Unverifiable (another error): assume it is fine; the next
    // append checks again.
    //
    // Through a new handle, like the cleaner's last look, and not a bare stat:
    // on Windows a log deleted while someone else still has it open stays
    // "delete pending" under its name until they close it, and std's
    // `fs::metadata` then falls back to the directory entry and succeeds, while
    // opening it fails with access denied. That is a deleted log too.
    let expected = own.len + record.len() as u64;
    match File::open(&path).and_then(|f| f.metadata()) {
        Ok(m) if m.len() < expected => return Ok(false),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(false);
        }
        _ => {}
    }
    own.len = expected;
    Ok(true)
}

/// How long a step on our own log waits out Windows refusing it for a
/// moment ([`transient`]).
const TRANSIENT_WAIT: Duration = Duration::from_secs(2);

/// How long after that a log still refused is read again.
const REREAD: Duration = Duration::from_secs(1);

/// What [`transient`] gave up on: another program still has the file.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct StillRefused(String);

fn still_refused(e: &SyncError) -> bool {
    matches!(e, SyncError::Io { source, .. }
        if source.get_ref().is_some_and(|e| e.is::<StillRefused>()))
}

/// `op` on our own log, tried again while Windows refuses it for a moment:
/// a log deleted while someone has it open stays "delete pending" under its
/// name until they close it (opening it, or renaming a file onto it, fails
/// with access denied meanwhile), and a program holding it without sharing
/// it (a virus scanner, a backup) makes opening it a sharing or lock
/// violation. A link used to fail on the first such refusal: a hub's store
/// said its project directory failed and saved nothing until it reopened
/// the link 5 seconds later; an app's shared-folder link went offline and
/// connected again. Still refused after `TRANSIENT_WAIT`: that error, its
/// message saying how long it waited (a log that was deleted is not found
/// by then, and repaired as usual). Other errors, and access denied for good
/// ([`is_transient`]), are returned at once. A Mac says "busy" of a file on a
/// share that a Windows computer has open.
///
/// The wait blocks the caller: `DirTransport` runs on a thread of its own
/// in the app and in the hub (`ThreadedTransport`), never on the UI's or
/// the relay's.
fn transient<T>(path: &Path, op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    transient_for(TRANSIENT_WAIT, path, op)
}

/// [`transient`], giving up after `wait`.
fn transient_for<T>(
    wait: Duration,
    path: &Path,
    mut op: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match op() {
            Err(e) if is_transient(&e, path) => {
                let waited = start.elapsed();
                if waited >= wait {
                    let message =
                        format!("{e} (still refused after {:.1} s)", waited.as_secs_f64());
                    return Err(io::Error::new(e.kind(), StillRefused(message)));
                }
                std::thread::sleep(LOCK_RETRY);
            }
            r => return r,
        }
    }
}

#[cfg(not(windows))]
fn is_transient(e: &io::Error, _: &Path) -> bool {
    e.kind() == io::ErrorKind::ResourceBusy
}

/// A refusal that passes: a sharing or lock violation (32, 33: another
/// program has the file open), or access denied while `path` (the log's
/// place) holds no directory and no read-only file. Windows also denies
/// access to a log deleted while someone has it open ("delete pending"), and
/// to a rename onto one held without sharing deletion; a directory or a
/// read-only file in the log's place denies it for good, so that fails at
/// once, as before (`a_log_refused_for_good_fails_at_once`).
#[cfg(windows)]
fn is_transient(e: &io::Error, path: &Path) -> bool {
    if matches!(e.raw_os_error(), Some(32 | 33)) {
        return true;
    }
    e.kind() == io::ErrorKind::PermissionDenied
        && !fs::metadata(path).is_ok_and(|m| m.is_dir() || m.permissions().readonly())
}

/// Create the directory `dir` if it is not there; its parent must be.
/// Writes create directories only like this, so a folder that went away is
/// never recreated (spec 4.3).
fn make_dir(dir: &Path) -> Result<(), SyncError> {
    match fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        // Some file systems (NFS) report an existing directory in a parent
        // we may not write as `PermissionDenied`, as `create_dir_all` allows.
        Err(_) if dir.is_dir() => Ok(()),
        Err(e) => Err(SyncError::io(dir)(e)),
    }
}

/// `dir` is there and is a directory (following links): `NotFound`,
/// `NotADirectory` or whatever else looking at it gave otherwise.
fn require_dir(dir: &Path) -> Result<(), SyncError> {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(SyncError::io(dir)(io::Error::from(
            io::ErrorKind::NotADirectory,
        ))),
        Err(e) => Err(SyncError::io(dir)(e)),
    }
}

/// The `updates/` of the project folder `root`, for a [`DirConfig::rejoin`].
/// `first` ([`DirConfig::first`]): made if there is none, when the project is
/// there; [`SyncError::NotShared`] if this user may not.
fn require_updates(root: &Path, first: bool) -> Result<(), SyncError> {
    let updates = root.join(UPDATES);
    let missing = |e: &SyncError| matches!(e, SyncError::Io { source, .. } if source.kind() == io::ErrorKind::NotFound);
    match require_dir(&updates) {
        Err(e) if first && missing(&e) => {}
        there => return there,
    }
    let manifest = root.join(MANIFEST);
    fs::metadata(&manifest).map_err(SyncError::io(&manifest))?;
    make_dir(&updates).map_err(|e| match e {
        SyncError::Io { source, .. } if crate::connection::read_only_error(&source) => {
            SyncError::NotShared {
                path: root.to_owned(),
                source,
            }
        }
        e => e,
    })
}

/// Take the advisory lock at `path` for `client`'s session. File systems without
/// locking are accepted as they are: the flag says whether we hold the lock.
fn lock_client(path: &Path, client: &ClientId) -> Result<(File, bool), SyncError> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        let opened = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path);
        let lock = match opened {
            Ok(f) => f,
            // A cleanup pass deletes a lock file while it still holds it open
            // (§4.7). On Windows (and SMB shares served by it) the name then
            // stays "delete pending" until that handle is closed, a moment
            // later, and opening it meanwhile fails with access denied; on POSIX
            // the open just creates a new file. So wait like for a held lock.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && Instant::now() < deadline => {
                std::thread::sleep(LOCK_RETRY);
                continue;
            }
            Err(e) => return Err(SyncError::io(path)(e)),
        };
        match lock.try_lock() {
            Ok(()) => match fs::metadata(path) {
                // A cleanup pass deleted the file we opened while it held the lock
                // (§4.7): lock the file that is there now.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => return Ok((lock, true)),
            },
            Err(fs::TryLockError::Error(_)) => return Ok((lock, false)),
            // Possibly a cleanup pass holding it for a moment.
            Err(fs::TryLockError::WouldBlock) => {}
        }
        if Instant::now() >= deadline {
            return Err(SyncError::ClientIdInUse(client.clone()));
        }
        std::thread::sleep(LOCK_RETRY);
    }
}

/// Whether the lock file we hold as `lock` is the one at `path`. Only what is
/// certain counts as another one: no file there, or one that is not ours. A
/// file that cannot be looked at just now is taken for ours.
fn is_still_at(lock: &File, path: &Path) -> bool {
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt as _;
        let id = |m: fs::Metadata| (m.dev(), m.ino());
        fs::metadata(path).and_then(|there| Ok(id(there) == id(lock.metadata()?)))
    };
    // Files have no number here, but a lock is held against every other handle,
    // this process's too. (Not on Unix: over NFS, closing the second handle
    // gives up the lock of the first.)
    #[cfg(not(unix))]
    let same = {
        let _ = lock;
        File::open(path).map(|there| there.try_lock_shared().is_err())
    };
    same.unwrap_or_else(|e| {
        !matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::StaleNetworkFileHandle
        )
    })
}

/// A new file name for [`DirTransport::probe_writable`]: a temporary file of
/// `client`'s in `updates/`, which [`DirTransport::remove_leftovers`] removes
/// if the probe could not.
fn write_probe_path(project: &Path, client: &ClientId) -> PathBuf {
    project
        .join(UPDATES)
        .join(format!("{client}{TMP_MARK}{}", new_generation()))
}

/// Every record of the log at `path`, decoded.
fn read_all_records(path: &Path) -> Result<Vec<Message>, SyncError> {
    let mut f = open_log_to_read(path).map_err(SyncError::io(path))?;
    let Some((_, _)) = read_header(&mut f).map_err(SyncError::io(path))? else {
        return Ok(Vec::new());
    };
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(SyncError::io(path))?;
    let (payloads, _) = parse_records(&buf);
    Ok(payloads
        .into_iter()
        .filter_map(|p| Message::decode(p).ok())
        .collect())
}

/// Files with extension `ext` under `dir`, as `(directory relative to `dir` with
/// '/' separators, file stem, path)`.
fn walk(dir: &Path, ext: &str) -> Vec<(String, String, PathBuf)> {
    let mut files = Vec::new();
    walk_files(dir, String::new(), 0, &mut files);
    files
        .into_iter()
        .filter_map(|(rel, _, path)| {
            if path.extension().and_then(|e| e.to_str()) != Some(ext) {
                return None;
            }
            let stem = path.file_stem()?.to_str()?.to_owned();
            Some((rel, stem, path))
        })
        .collect()
}

/// Every file under `dir`, as `(directory relative to the walk root with '/'
/// separators, file name, path)`.
fn walk_files(dir: &Path, rel: String, depth: usize, out: &mut Vec<(String, String, PathBuf)>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        #[cfg(test)]
        if seam::unlisted(&path) {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if kind.is_dir() {
            let child = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            walk_files(&path, child, depth + 1, out);
        } else {
            out.push((rel.clone(), name, path));
        }
    }
}

/// Our own clock. Tests can set it ahead (`seam::set_clock_ahead`).
fn local_now() -> SystemTime {
    let now = SystemTime::now();
    #[cfg(test)]
    let now = now + seam::clock_ahead();
    now
}

/// How long ago `path` was modified; `None` if it does not exist. Unknown or
/// future times count as "just now".
fn file_age(path: &Path, now: SystemTime) -> Option<Duration> {
    match fs::metadata(path) {
        Ok(m) => Some(
            m.modified()
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .unwrap_or_default(),
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some(Duration::ZERO),
    }
}

/// Record a sign of life of `owner` `age` ago (keeping the youngest).
fn note_idle(idle: &mut BTreeMap<String, Duration>, owner: &str, age: Duration) {
    idle.entry(owner_key(owner))
        .and_modify(|a| *a = (*a).min(age))
        .or_insert(age);
}

/// The client a file of `owner` (as a directory listing spells it) belongs to,
/// for the cleanup pass. Client IDs are case-sensitive, but on case-insensitive
/// file systems (APFS by default, NTFS, most SMB shares) `Bob` and `bob` share
/// one log, lock and presence file, and a listing shows the case the file was
/// created with: so `bob`'s log may be listed as `Bob.log` next to
/// `bob.presence`. Ignoring case keeps one client's signs of life (and the
/// cleaner's own files) together. Where case matters (Linux) it only makes two
/// such clients look like one, so the pass deletes less, never more.
fn owner_key(owner: &str) -> String {
    owner.to_ascii_lowercase()
}

/// Whether the log `m` (owner `y`) holds everything in the log `l` (owner `x`), so
/// that `l` may be deleted in its favour (§4.7, rules 3 and 4). `l` must be
/// `complete` for its `vmax` to mean anything; the caller checks that.
fn may_replace(m: &LogSummary, y: &str, l: &LogSummary, x: &str) -> bool {
    let holds = |container: &LogSummary, vmax: &VersionVector| {
        container
            .base
            .as_ref()
            .is_some_and(|base| base.includes_vv(vmax))
    };
    // `m.vmax` only counts the records we understand, so `l` may look like a
    // container of `m` when it is not: that only makes us stricter.
    holds(m, &l.vmax) && (!holds(l, &m.vmax) || x < y)
}

/// Read the log of `doc` at `path` for the cleanup. If it is still the
/// generation `prev` (an earlier summary of it) summarized, only the bytes
/// after `prev` are read: the owner only ever appends to a generation, so what
/// `prev` covers is unchanged. At most about `max_read` bytes are read (more
/// only to take in one whole record); if that is not the end of the log, the
/// summary is `partial` and the next call goes on from there, unless the read
/// stopped at a corrupt record or found no usable header: then the summary
/// ends there, not complete (the next call would stop at the same place).
/// `Ok(None)`: it changed while being read.
fn summarize_log(
    path: &Path,
    doc: &DocKey,
    prev: Option<&LogSummary>,
    max_read: u64,
) -> io::Result<Option<LogSummary>> {
    let stamp = |m: fs::Metadata| (m.len(), m.modified().ok());
    let mut f = open_log_to_read(path)?;
    // The handle's attributes: opening revalidates them (NFS close-to-open).
    let before = stamp(f.metadata()?);
    let mut cont = None;
    if let Some(prev) = prev.filter(|p| p.end <= before.0)
        && let Some(generation) = &prev.generation
        && read_header(&mut f)?
            .is_some_and(|(h, _)| &h.generation == generation && h.doc == doc.as_str())
    {
        cont = Some(prev.clone());
    }
    let start = cont.as_ref().map_or(0, |p| p.end);
    let size = before.0.saturating_sub(start);
    // A record larger than `max_read` is read whole, or the next call would
    // start at the same place again.
    let mut want = size.min(max_read.max(1));
    if want < size {
        f.seek(SeekFrom::Start(start))?;
        let mut head = [0u8; RECORD_HEADER];
        if f.read_exact(&mut head).is_ok() {
            let len = u64::from(u32::from_le_bytes(head[..4].try_into().expect("4 bytes")));
            if len <= MAX_RECORD as u64 {
                want = want.max((RECORD_HEADER as u64 + len).min(size));
            }
        }
    }
    f.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    (&mut f).take(want).read_to_end(&mut bytes)?;
    let after = stamp(f.metadata()?);
    if before != after || bytes.len() as u64 != want {
        return Ok(None);
    }
    let mut partial = want < size;
    let mut summary = match cont {
        Some(mut summary) => {
            summary.stamp = after;
            summary.extend(&bytes, doc);
            summary
        }
        None => summarize(&bytes, doc, after),
    };
    // Short of the end of the log, a read that stopped before the end of its
    // chunk at anything but a record the chunk cut off (a corrupt record: bit
    // rot, zeroed blocks after a crash; or no usable header) ends the summary
    // there, not complete, as a read of the whole log would: the next read
    // would start and stop at the same place.
    if partial {
        let used = usize::try_from(summary.end.saturating_sub(start)).unwrap_or(usize::MAX);
        let rest = bytes.get(used..).unwrap_or_default();
        if summary.generation.is_none() || !cut_off(rest) {
            partial = false;
        }
    }
    if partial {
        summary.complete = false;
    }
    summary.partial = partial;
    Ok(Some(summary))
}

/// Whether `rest`, what follows the last intact record read, starts with a
/// record the end of what was read cut off (rather than one that is not
/// intact).
fn cut_off(rest: &[u8]) -> bool {
    if rest.len() < RECORD_HEADER {
        return true;
    }
    let len = u32::from_le_bytes(rest[..4].try_into().expect("4 bytes")) as usize;
    len <= MAX_RECORD && rest.len() - RECORD_HEADER < len
}

/// Summary of the whole log `bytes` of `doc` (read at `stamp`).
fn summarize(bytes: &[u8], doc: &DocKey, stamp: (u64, Option<SystemTime>)) -> LogSummary {
    let mut summary = LogSummary {
        stamp,
        generation: None,
        end: 0,
        records: 0,
        base: None,
        vmax: VersionVector::new(),
        understood: false,
        complete: false,
        partial: false,
    };
    let Some((payload, size)) = next_record(bytes) else {
        return summary;
    };
    let header = (payload.len() <= MAX_HEADER)
        .then(|| parse_header(payload))
        .flatten();
    let Some(header) = header.filter(|h| h.doc == doc.as_str()) else {
        return summary;
    };
    summary.generation = Some(header.generation);
    summary.end = size as u64;
    summary.understood = true;
    summary.extend(&bytes[size..], doc);
    summary
}

impl LogSummary {
    /// Take in `bytes`, the part of the log that follows `end`.
    fn extend(&mut self, bytes: &[u8], doc: &DocKey) {
        let (records, used) = parse_records(bytes);
        for payload in records {
            let first = self.records == 0;
            self.records += 1;
            let (snapshot, version, data) = match Message::decode(payload) {
                Ok(Message::Updates {
                    doc: d,
                    version,
                    data,
                }) if d == *doc => (false, version, data),
                Ok(Message::Snapshot {
                    doc: d,
                    version,
                    data,
                }) if d == *doc => (true, version, data),
                _ => {
                    self.understood = false;
                    continue;
                }
            };
            self.vmax.merge(&version);
            match LoroDoc::decode_import_blob_meta(&data, true) {
                Ok(meta) => {
                    self.vmax.merge(&meta.partial_end_vv);
                    if first && snapshot && meta.mode == EncodedBlobMode::Snapshot {
                        self.base = Some(meta.partial_end_vv);
                    }
                }
                Err(_) => self.understood = false,
            }
        }
        self.end += used as u64;
        self.complete = self.understood && used == bytes.len();
    }
}

fn new_generation() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Open another client's log (or a log the cleanup reads) to read what is in
/// it now, not what this computer remembers of it.
pub(crate) fn open_log_to_read(path: &Path) -> io::Result<File> {
    #[cfg(feature = "test-nas")]
    {
        File::open_uncached(path)
    }
    #[cfg(not(feature = "test-nas"))]
    {
        bae_model::durable::open_uncached(path)
    }
}

fn checksum(payload: &[u8]) -> [u8; 8] {
    let hash = blake3::hash(payload);
    let mut sum = [0u8; 8];
    sum.copy_from_slice(&hash.as_bytes()[..8]);
    sum
}

/// A record payload larger than the writer may write ([`encode_record`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordTooLarge {
    pub size: usize,
    pub limit: usize,
}

impl std::fmt::Display for RecordTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} bytes is larger than a log record ({} bytes)",
            self.size, self.limit
        )
    }
}

/// `len: u32 LE`, `blake3(payload)[..8]`, payload. A payload over `limit`
/// (at most `MAX_RECORD`, the most readers take) is refused before anything
/// is copied or hashed.
pub(crate) fn encode_record(payload: &[u8], limit: usize) -> Result<Vec<u8>, RecordTooLarge> {
    let too_large = RecordTooLarge {
        size: payload.len(),
        limit: limit.min(MAX_RECORD),
    };
    if payload.len() > too_large.limit {
        return Err(too_large);
    }
    let len = u32::try_from(payload.len()).map_err(|_| too_large)?;
    let mut out = Vec::with_capacity(RECORD_HEADER + payload.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&checksum(payload));
    out.extend_from_slice(payload);
    Ok(out)
}

/// Complete, intact records at the start of `buf`, and how many bytes they span.
/// Stops at the first incomplete or corrupt record.
pub(crate) fn parse_records(buf: &[u8]) -> (Vec<&[u8]>, usize) {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some((payload, size)) = next_record(&buf[pos..]) {
        out.push(payload);
        pos += size;
    }
    (out, pos)
}

/// The record at the start of `buf` and its size, if it is complete and intact.
fn next_record(buf: &[u8]) -> Option<(&[u8], usize)> {
    if buf.len() < RECORD_HEADER {
        return None;
    }
    let len = u32::from_le_bytes(buf[..4].try_into().expect("4 bytes")) as usize;
    if len > MAX_RECORD || buf.len() - RECORD_HEADER < len {
        return None;
    }
    let payload = &buf[RECORD_HEADER..RECORD_HEADER + len];
    (buf[4..RECORD_HEADER] == checksum(payload)).then_some((payload, RECORD_HEADER + len))
}

/// Why a log is left alone.
const NEWER_LOG: &str = "written by a newer version of BAE";

/// Why a document's log is not written ([`DirTransport::refuse_same_files`]),
/// before the name of the document whose log it would be.
const SAME_FILES: &str = "its log would be the same file as the log of";

/// Why that is ([`SAME_FILES`]), after the other document's name.
const SAME_FILES_WHY: &str = "(the names differ only in case or Unicode form, which macOS and \
     Windows do not tell apart in file names)";

/// [`file_key_of`] of `doc`'s name.
fn file_key(doc: &DocKey) -> String {
    file_key_of(doc.as_str())
}

/// A document's name as file names on macOS, Windows and most SMB shares
/// compare it: case and Unicode normalization form do not count (spec 4.1).
fn file_key_of(name: &str) -> String {
    bae_model::file_key(name)
}

/// A log's first record, as far as this build can tell.
#[derive(Debug)]
enum Header {
    /// A header this build reads, and the size of its record.
    Known(LogHeader, u64),
    /// A complete, intact header of this format but a newer `version`: the log
    /// is not ours to read, rewrite, rename or delete.
    Newer(u64),
    /// Not (yet) a complete, intact header of this format.
    Unreadable,
}

/// The header record at the start of `f`, and its size; `None` if it is not
/// (yet) complete and intact, or from a newer format version.
fn read_header(f: &mut File) -> io::Result<Option<(LogHeader, u64)>> {
    Ok(match read_header_kind(f)? {
        Header::Known(header, len) => Some((header, len)),
        Header::Newer(_) | Header::Unreadable => None,
    })
}

/// What the record at the start of `f` is ([`Header`]).
fn read_header_kind(f: &mut File) -> io::Result<Header> {
    f.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; RECORD_HEADER];
    if let Err(e) = f.read_exact(&mut head) {
        return if e.kind() == io::ErrorKind::UnexpectedEof {
            Ok(Header::Unreadable)
        } else {
            Err(e)
        };
    }
    let len = u32::from_le_bytes(head[..4].try_into().expect("4 bytes")) as usize;
    if len > MAX_HEADER {
        return Ok(Header::Unreadable);
    }
    let mut payload = vec![0u8; len];
    if let Err(e) = f.read_exact(&mut payload) {
        return if e.kind() == io::ErrorKind::UnexpectedEof {
            Ok(Header::Unreadable)
        } else {
            Err(e)
        };
    }
    if head[4..] != checksum(&payload) {
        return Ok(Header::Unreadable);
    }
    if let Some(version) = newer_version(&payload) {
        return Ok(Header::Newer(version));
    }
    Ok(match parse_header(&payload) {
        Some(header) => Header::Known(header, (RECORD_HEADER + len) as u64),
        None => Header::Unreadable,
    })
}

/// The version of a header record's payload of this format but newer than this
/// build reads (whatever else it holds).
fn newer_version(payload: &[u8]) -> Option<u64> {
    #[derive(Deserialize)]
    struct Probe {
        format: String,
        version: u64,
    }
    let probe = bae_model::read_json::<Probe>(payload).ok()?;
    (probe.format == LOG_FORMAT && probe.version > u64::from(LOG_VERSION)).then_some(probe.version)
}

/// A header record's payload, if it is one this build can read.
fn parse_header(payload: &[u8]) -> Option<LogHeader> {
    let header = bae_model::read_json::<LogHeader>(payload).ok()?;
    (header.format == LOG_FORMAT && header.version <= LOG_VERSION).then_some(header)
}

/// Test seams: unit tests act at the moments another process could interfere.
#[cfg(test)]
mod seam {
    use std::cell::{Cell, RefCell};
    use std::path::Path;
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Point {
        /// `append_checked` opened our log and is about to write to it.
        AppendOpened,
        /// `write_fresh` is about to look at what is in our log's place
        /// before it writes a new log there.
        FreshWrite,
        /// A cleanup pass is about to check the container of a departed log on
        /// disk.
        ContainerCheck,
    }

    type Hook = Box<dyn FnMut(Point, &Path)>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
        static CLOCK_AHEAD: Cell<Duration> = const { Cell::new(Duration::ZERO) };
        static UNLISTED: RefCell<Vec<std::path::PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    /// Listings on this thread leave out the files at `paths`, as an SMB
    /// client listing a folder from its cache does (#1222), until `[]`.
    pub(super) fn unlist(paths: &[&Path]) {
        UNLISTED.with(|u| *u.borrow_mut() = paths.iter().map(|p| p.to_path_buf()).collect());
    }

    pub(super) fn unlisted(path: &Path) -> bool {
        UNLISTED.with(|u| u.borrow().iter().any(|p| p == path))
    }

    /// Our own clock (`local_now`) runs this far ahead on this thread.
    pub(super) fn set_clock_ahead(by: Duration) {
        CLOCK_AHEAD.with(|c| c.set(by));
    }

    pub(super) fn clock_ahead() -> Duration {
        CLOCK_AHEAD.with(Cell::get)
    }

    /// Run `hook` at every seam this thread passes, until `clear`.
    pub(super) fn set(hook: impl FnMut(Point, &Path) + 'static) {
        HOOK.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
    }

    pub(super) fn clear() {
        HOOK.with(|h| *h.borrow_mut() = None);
    }

    /// Seams passed while the hook runs (it may drive another transport) are
    /// not hooked again.
    pub(super) fn hit(point: Point, path: &Path) {
        HOOK.with(|h| {
            if let Ok(mut hook) = h.try_borrow_mut()
                && let Some(hook) = hook.as_mut()
            {
                hook(point, path);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_stop_at_torn_or_corrupt_data() {
        let mut log = encode_record(b"one", MAX_RECORD).unwrap();
        log.extend(encode_record(b"two", MAX_RECORD).unwrap());
        let full = log.len();
        log.extend(encode_record(b"three", MAX_RECORD).unwrap());
        for cut in full..log.len() {
            let (records, used) = parse_records(&log[..cut]);
            assert_eq!(records, vec![&b"one"[..], b"two"]);
            assert_eq!(used, full);
        }
        let (records, used) = parse_records(&log);
        assert_eq!(records.len(), 3);
        assert_eq!(used, log.len());
        let mut bad = log.clone();
        bad[full + RECORD_HEADER] ^= 1;
        assert_eq!(parse_records(&bad).0.len(), 2);
    }

    fn header(doc: &str) -> Vec<u8> {
        let header = LogHeader {
            format: LOG_FORMAT.to_owned(),
            version: LOG_VERSION,
            doc: doc.to_owned(),
            client: "x".to_owned(),
            generation: new_generation(),
        };
        encode_record(&serde_json::to_vec(&header).unwrap(), MAX_HEADER).unwrap()
    }

    fn record(msg: Message) -> Vec<u8> {
        encode_record(&msg.encode(), MAX_RECORD).unwrap()
    }

    /// A Loro document at two versions: its snapshot at the first, its update
    /// from the first to the second.
    fn two_versions() -> (VersionVector, Vec<u8>, VersionVector, Vec<u8>) {
        use bae_model::loro::ExportMode;
        let doc = LoroDoc::new();
        doc.get_map("m").insert("a", 1).unwrap();
        doc.commit();
        let v1 = doc.oplog_vv();
        let snapshot = doc.export(ExportMode::Snapshot).unwrap();
        doc.get_map("m").insert("b", 2).unwrap();
        doc.commit();
        let v2 = doc.oplog_vv();
        let update = doc.export(ExportMode::updates(&v1)).unwrap();
        (v1, snapshot, v2, update)
    }

    #[test]
    fn summaries_bound_what_a_log_holds() {
        let root = DocKey::parse("root").unwrap();
        let other = DocKey::parse("anim/a").unwrap();
        let (v1, snapshot, v2, update) = two_versions();
        let snap = |doc: &DocKey| {
            record(Message::Snapshot {
                doc: doc.clone(),
                version: v1.clone(),
                data: snapshot.clone(),
            })
        };
        let upd = |doc: &DocKey, data: &[u8]| {
            record(Message::Updates {
                doc: doc.clone(),
                version: v2.clone(),
                data: data.to_vec(),
            })
        };
        let summary = |parts: &[Vec<u8>]| summarize(&parts.concat(), &root, (0, None));

        // Starts with a snapshot: self-contained up to exactly the snapshot; the
        // later delta only raises the upper bound.
        let s = summary(&[header("root"), snap(&root), upd(&root, &update)]);
        assert!(s.complete);
        assert_eq!(s.base, Some(v1.clone()));
        assert_eq!(s.vmax, v2);
        // Starts with a delta: not self-contained, even with a snapshot later.
        let s = summary(&[header("root"), upd(&root, &update), snap(&root)]);
        assert!(s.complete);
        assert_eq!(s.base, None);
        assert_eq!(s.vmax, v2);

        // Anything we do not understand makes the log incomplete.
        let full = [header("root"), snap(&root), upd(&root, &update)].concat();
        let cases: Vec<(&str, Vec<u8>)> = vec![
            (
                "unknown message type",
                encode_record(&[0x7f, 1, 2, 3], MAX_RECORD).unwrap(),
            ),
            ("not a Loro blob", upd(&root, b"not loro")),
            ("record of another document", upd(&other, &update)),
            ("torn tail", upd(&root, &update)[..20].to_vec()),
        ];
        for (what, extra) in cases {
            let s = summary(&[full.clone(), extra]);
            assert!(!s.complete, "{what}");
            assert_eq!(s.base, Some(v1.clone()), "{what}");
        }
        let s = summary(&[header("anim/a"), snap(&root)]);
        assert!(!s.complete, "header of another document");
        assert_eq!(s.base, None);
        let mut corrupt = header("root");
        corrupt[RECORD_HEADER] ^= 1;
        assert!(!summary(&[corrupt, snap(&root)]).complete, "corrupt header");
    }

    #[test]
    fn a_log_is_only_replaced_by_one_that_holds_it() {
        let (v1, _, v2, _) = two_versions();
        let log = |base: Option<&VersionVector>, vmax: &VersionVector| LogSummary {
            stamp: (0, None),
            generation: Some(new_generation()),
            end: 0,
            records: 1,
            base: base.cloned(),
            vmax: vmax.clone(),
            understood: true,
            complete: true,
            partial: false,
        };
        let small = log(Some(&v1), &v1);
        let full = log(Some(&v2), &v2);
        // Strictly smaller: only that one goes, whatever the IDs.
        assert!(may_replace(&full, "a", &small, "z"));
        assert!(!may_replace(&small, "z", &full, "a"));
        // A snapshot followed by more: its base is what counts as held.
        let more = log(Some(&v1), &v2);
        assert!(!may_replace(&more, "a", &full, "z"));
        assert!(may_replace(&full, "z", &more, "a"));
        assert!(may_replace(&full, "a", &more, "z"));
        // Not self-contained: never a container, so it may go even when its
        // versions equal the container's and its ID is larger.
        let deltas = log(None, &v2);
        assert!(!may_replace(&deltas, "a", &small, "z"));
        assert!(may_replace(&full, "a", &deltas, "z"));
        // Holding exactly the same: only the smaller ID goes, so two cleaners can
        // never delete both.
        assert!(may_replace(&full, "b", &full.clone(), "a"));
        assert!(!may_replace(&full, "a", &full.clone(), "b"));
    }

    /// Snapshots of one Loro document at two versions, and the update between.
    struct Blobs {
        v1: VersionVector,
        snap1: Vec<u8>,
        v2: VersionVector,
        snap2: Vec<u8>,
        update: Vec<u8>,
    }

    fn blobs() -> Blobs {
        use bae_model::loro::ExportMode;
        let doc = LoroDoc::new();
        doc.get_map("m").insert("a", 1).unwrap();
        doc.commit();
        let v1 = doc.oplog_vv();
        let snap1 = doc.export(ExportMode::Snapshot).unwrap();
        doc.get_map("m").insert("b", 2).unwrap();
        doc.commit();
        Blobs {
            update: doc.export(ExportMode::updates(&v1)).unwrap(),
            v1,
            snap1,
            v2: doc.oplog_vv(),
            snap2: doc.export(ExportMode::Snapshot).unwrap(),
        }
    }

    fn root() -> DocKey {
        DocKey::parse("root").unwrap()
    }

    fn updates(version: &VersionVector, data: &[u8]) -> Message {
        Message::Updates {
            doc: root(),
            version: version.clone(),
            data: data.to_vec(),
        }
    }

    fn snapshot(version: &VersionVector, data: &[u8]) -> Message {
        Message::Snapshot {
            doc: root(),
            version: version.clone(),
            data: data.to_vec(),
        }
    }

    fn quick() -> DirConfig {
        DirConfig {
            poll_interval: Duration::ZERO,
            watch: false,
            ..DirConfig::default()
        }
    }

    fn transport(dir: &Path, id: &str, config: DirConfig) -> DirTransport {
        DirTransport::open(dir, ClientId::new(id).unwrap(), config).unwrap()
    }

    /// Everything the transport has for its session now, polling as needed.
    fn drain(t: &mut DirTransport) -> Vec<Message> {
        std::iter::from_fn(|| t.recv().unwrap()).collect()
    }

    /// The first edit of someone who just opened the project: the others have
    /// it without scanning the folder for the new log.
    #[test]
    fn an_edit_reaches_the_others_without_a_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut a = transport(tmp.path(), "a", quick());
        let sent = a.start_live(Arc::new(|| {})).unwrap();
        drain(&mut a);
        let presence = Message::Presence {
            client: ClientId::new("a").unwrap(),
            seq: 2,
            ttl_ms: 60_000,
            state: serde_json::to_vec(&crate::PresenceState::default()).ok(),
        };
        sent.send(presence).unwrap();
        let until = |what: &str, ready: &mut dyn FnMut() -> bool| {
            let limit = Instant::now() + Duration::from_secs(5);
            while !ready() {
                assert!(Instant::now() < limit, "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let heartbeat = tmp.path().join(PRESENCE).join("a.presence");
        until("no heartbeat", &mut || heartbeat.exists());
        // Scans once, when it opens.
        let once = DirConfig {
            poll_interval: Duration::from_secs(3600),
            ..quick()
        };
        let mut r = transport(tmp.path(), "r", once);
        let got = r.start_live(Arc::new(|| {})).unwrap();
        drain(&mut r);
        until("not followed", &mut || got.recv().is_some());
        drain(&mut r);
        let polls = r.stats().polls;
        a.send(updates(&b.v1, &b.snap1)).unwrap();
        a.send(updates(&b.v2, &b.update)).unwrap();
        let mut data = Vec::new();
        until("the edits wait for a scan", &mut || {
            if let Some(Ok(Message::Updates { data: d, .. })) = got.recv() {
                data.push(d);
            }
            data.len() == 2
        });
        assert_eq!(data, [b.snap1.clone(), b.update.clone()]);
        assert_eq!(r.stats().polls, polls);
    }

    /// Our log is there before the first edit, holds nothing and claims
    /// nothing, and goes on with that edit.
    #[test]
    fn a_log_is_started_when_the_project_opens() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut other = transport(tmp.path(), "other", quick());
        drain(&mut other);
        other.send(updates(&b.v1, &b.snap1)).unwrap();
        let mut a = transport(tmp.path(), "a", quick());
        let _front = a.start_live(Arc::new(|| {})).unwrap();
        drain(&mut a);
        let me = ClientId::new("a").unwrap();
        a.send(Message::hello(me.clone(), vec![(root(), b.v1.clone())]))
            .unwrap();
        a.config.poll_interval = Duration::from_secs(3600);
        a.poll_now = false;
        let path = a.log_path(&root());
        for _ in 0..4 {
            drain(&mut a);
        }
        let (records, _) = {
            let mut f = File::open(&path).unwrap();
            read_header(&mut f).unwrap().unwrap();
            let mut rest = Vec::new();
            f.read_to_end(&mut rest).unwrap();
            (parse_records(&rest).0.len(), ())
        };
        assert_eq!(records, 0);
        assert!(
            read::claims(tmp.path(), Some(&ClientId::new("other").unwrap()))
                .unwrap()
                .claimed
                .is_empty()
        );
        a.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(summary_of(&path).records, 1);
        assert_eq!(drain(&mut other).len(), 1);
    }

    /// The folder is scanned less often while the edits of everyone who has
    /// the project open come without: a scan holds up what we write.
    #[test]
    fn those_who_are_followed_need_few_scans() {
        let tmp = tempfile::tempdir().unwrap();
        let config = DirConfig {
            poll_interval: Duration::from_millis(200),
            watch: false,
            ..DirConfig::default()
        };
        let presence = |id: &str| Message::Presence {
            client: ClientId::new(id).unwrap(),
            seq: 2,
            ttl_ms: 60_000,
            state: serde_json::to_vec(&crate::PresenceState::default()).ok(),
        };
        let mut t = transport(tmp.path(), "t", config);
        let _front = t.start_live(Arc::new(|| {})).unwrap();
        let polls_in = |t: &mut DirTransport, time: u64| {
            let (before, end) = (
                t.stats().polls,
                Instant::now() + Duration::from_millis(time),
            );
            while Instant::now() < end {
                drain(t);
                std::thread::sleep(Duration::from_millis(5));
            }
            t.stats().polls - before
        };
        let mut a = transport(tmp.path(), "a", quick());
        let sent = a.start_live(Arc::new(|| {})).unwrap();
        sent.send(presence("a")).unwrap();
        let limit = Instant::now() + Duration::from_secs(5);
        while t.here.values().copied().collect::<Vec<_>>() != [true] {
            drain(&mut t);
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(polls_in(&mut t, 1700) <= 3);
        // Somebody without a live file: as often as before.
        let mut old = transport(tmp.path(), "old", quick());
        old.send(presence("old")).unwrap();
        polls_in(&mut t, 900);
        assert_eq!(t.here.len(), 2);
        assert!(polls_in(&mut t, 1700) >= 5);
    }

    /// Between the scans, who comes is seen as soon as with one.
    #[test]
    fn a_newcomer_is_seen_without_a_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let config = DirConfig {
            poll_interval: Duration::from_secs(1),
            watch: false,
            ..DirConfig::default()
        };
        let presence = |id: &str| Message::Presence {
            client: ClientId::new(id).unwrap(),
            seq: 2,
            ttl_ms: 60_000,
            state: serde_json::to_vec(&crate::PresenceState::default()).ok(),
        };
        let mut a = transport(tmp.path(), "a", quick());
        let sent = a.start_live(Arc::new(|| {})).unwrap();
        sent.send(presence("a")).unwrap();
        let mut t = transport(tmp.path(), "t", config);
        let _front = t.start_live(Arc::new(|| {})).unwrap();
        let until = |t: &mut DirTransport, done: &dyn Fn(&DirTransport) -> bool| {
            let limit = Instant::now() + Duration::from_secs(5);
            while !done(t) {
                drain(t);
                assert!(Instant::now() < limit);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // Followed, and the scan done that whoever is new asks for.
        until(&mut t, &|t| t.here.values().eq([&true]));
        let end = Instant::now() + Duration::from_millis(600);
        until(&mut t, &|_| Instant::now() > end);
        t.last_poll = Some(Instant::now());
        let polls = t.stats().polls;
        let mut b = transport(tmp.path(), "b", quick());
        let sent = b.start_live(Arc::new(|| {})).unwrap();
        sent.send(presence("b")).unwrap();
        // (Their first heartbeat may come before their live file: then a scan
        // follows.)
        let limit = Instant::now() + Duration::from_secs(5);
        while !t.recv().unwrap().is_some_and(
            |m| matches!(m, Message::Presence { client, .. } if client.as_str() == "b"),
        ) {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(t.stats().polls, polls);
    }

    /// A scan would hold up the value a drag ends with.
    #[test]
    fn the_folder_is_not_scanned_while_we_drag() {
        let tmp = tempfile::tempdir().unwrap();
        let mut t = transport(tmp.path(), "a", quick());
        let sent = t.start_live(Arc::new(|| {})).unwrap();
        drain(&mut t);
        let mut state = crate::PresenceState::default();
        state.extra.insert("preview".into(), 1.into());
        let drag = |seq| Message::Presence {
            client: ClientId::new("a").unwrap(),
            seq,
            ttl_ms: 60_000,
            state: serde_json::to_vec(&state).ok(),
        };
        sent.send(drag(2)).unwrap();
        let limit = Instant::now() + Duration::from_secs(5);
        while !t.live.as_ref().unwrap().drags(Instant::now()) {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
        let polls = t.stats().polls;
        for _ in 0..5 {
            drain(&mut t);
        }
        assert_eq!(t.stats().polls, polls);
        // Let go: as before.
        std::thread::sleep(Duration::from_millis(550));
        drain(&mut t);
        assert!(t.stats().polls > polls);
    }

    /// What a drag ends with is one record in a log that was silent all the
    /// while: it must not wait for the next scan of the folder.
    #[test]
    fn a_log_is_followed_again_once_its_owner_drags() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut a = transport(tmp.path(), "a", quick());
        let sent = a.start_live(Arc::new(|| {})).unwrap();
        let presence = |seq: u64, preview: bool| {
            let mut state = crate::PresenceState::default();
            if preview {
                state.extra.insert("preview".into(), seq.into());
            }
            Message::Presence {
                client: ClientId::new("a").unwrap(),
                seq,
                ttl_ms: 60_000,
                state: serde_json::to_vec(&state).ok(),
            }
        };
        a.send(updates(&b.v1, &b.snap1)).unwrap();
        sent.send(presence(2, false)).unwrap();
        let heartbeat = tmp.path().join(PRESENCE).join("a.presence");
        let until = |what: &str, ready: &mut dyn FnMut() -> bool| {
            let limit = Instant::now() + Duration::from_secs(5);
            while !ready() {
                assert!(Instant::now() < limit, "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until("no heartbeat", &mut || heartbeat.exists());

        // Scans once, when it opens.
        let once = DirConfig {
            poll_interval: Duration::from_secs(3600),
            ..quick()
        };
        let mut r = transport(tmp.path(), "r", once);
        let got = r.start_live(Arc::new(|| {})).unwrap();
        drain(&mut r);
        std::thread::sleep(Duration::from_millis(5300));
        while got.recv().is_some() {}

        sent.send(presence(4, true)).unwrap();
        until("no preview", &mut || {
            matches!(got.recv(), Some(Ok(Message::Presence { seq: 4, .. })))
        });
        drain(&mut r);
        a.send(updates(&b.v2, &b.update)).unwrap();
        until("the edit waits for a scan", &mut || {
            assert!(drain(&mut r).is_empty(), "not by a scan");
            matches!(got.recv(), Some(Ok(Message::Updates { .. })))
        });
    }

    fn summary_of(path: &Path) -> LogSummary {
        summarize(&fs::read(path).unwrap(), &root(), (0, None))
    }

    fn append_bytes(path: &Path, bytes: &[u8]) {
        OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }

    /// Replace the file at `path` as an owner rewriting its log does.
    fn replace(path: &Path, bytes: &[u8]) {
        let tmp = path.with_extension("tmp-test");
        fs::write(&tmp, bytes).unwrap();
        fs::rename(&tmp, path).unwrap();
    }

    /// Temporary files of ours are removed when we open the folder writable,
    /// also with the cleanup off (the default): probe files whose delete
    /// failed (`probe_writable`, the clock probe) and what a crash left in
    /// document folders and `presence/` (`remove_leftovers`); others' files
    /// are left alone. `probe_lock` tells a lock file we can open, or none,
    /// from one we cannot.
    #[test]
    fn our_leftover_probe_files_are_removed_on_open() {
        let tmp = tempfile::tempdir().unwrap();
        let updates = tmp.path().join(UPDATES);
        fs::create_dir_all(updates.join("root")).unwrap();
        fs::create_dir_all(tmp.path().join(PRESENCE)).unwrap();
        let a = ClientId::new("a").unwrap();
        // What `probe_writable` leaves when it cannot delete its file.
        let probe = write_probe_path(tmp.path(), &a);
        fs::write(&probe, b"").unwrap();
        let ours = [
            "updates/a.tmp-1",
            "updates/root/a.tmp-4",
            "presence/a.tmp-7",
        ];
        let others = [
            "updates/b.tmp-3",
            "updates/ab.tmp-5",
            "updates/root/b.tmp-6",
            "presence/b.tmp-8",
        ];
        for name in ours.iter().chain(&others) {
            fs::write(tmp.path().join(name), b"").unwrap();
        }
        assert_eq!(DirConfig::default().inactive_after, None);
        assert!(
            DirTransport::probe_lock(tmp.path(), &a).unwrap(),
            "no lock file"
        );
        let t = transport(tmp.path(), "a", DirConfig::default());
        assert!(!probe.exists(), "{}", probe.display());
        for gone in ours {
            assert!(!tmp.path().join(gone).exists(), "{gone}");
        }
        for kept in others.iter().chain(&["updates/a.lock"]) {
            assert!(tmp.path().join(kept).exists(), "{kept}");
        }
        assert_eq!(t.stats().stale_files_removed, 4);
        assert!(t.last_error().is_none(), "{:?}", t.last_error());
        // A probe of ours that can write leaves nothing behind.
        assert!(DirTransport::probe_writable(tmp.path(), &a).unwrap());
        let left: Vec<_> = fs::read_dir(&updates)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("a."))
            .collect();
        assert_eq!(left, ["a.lock"]);
        // Held by `t`: still opens (the lock is advisory).
        assert!(DirTransport::probe_lock(tmp.path(), &a).unwrap());
        drop(t);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let lock = updates.join("a.lock");
            fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).unwrap();
            // Permissions do not apply to root.
            if OpenOptions::new().write(true).open(&lock).is_err() {
                assert!(!DirTransport::probe_lock(tmp.path(), &a).unwrap());
            }
        }
    }

    #[test]
    fn a_snapshot_replaces_the_own_log_only_if_it_holds_all_of_it() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        // An earlier session wrote an update at v2.
        let mut t = transport(tmp.path(), "a", quick());
        t.send(updates(&b.v2, &b.update)).unwrap();
        let path = t.log_path(&root());
        drop(t);
        // The next session starts from an older state (the saved project). Its
        // snapshot lacks what the log has: appended to the log, not put in its
        // place.
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        let before = fs::read(&path).unwrap();
        t.send(snapshot(&b.v1, &b.snap1)).unwrap();
        let after = fs::read(&path).unwrap();
        assert!(after.len() > before.len() && after.starts_with(&before));
        assert_eq!(t.stats().compactions, 0);
        assert_eq!(t.stats().snapshots_appended, 1);
        assert_eq!(summary_of(&path).records, 2);
        // One that holds everything does replace it.
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        let s = summary_of(&path);
        assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
        assert_eq!(t.stats().compactions, 1);
        // So does one after a later append, which only had to cover more.
        t.send(updates(&b.v2, &b.update)).unwrap();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(summary_of(&path).records, 1);
        assert_eq!(t.stats().compactions, 2);
        assert_eq!(t.stats().snapshots_appended, 1);
    }

    #[test]
    fn a_record_lost_to_a_log_deleted_while_appending_is_noticed() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        // Between our length check and our write, a cleanup pass elsewhere took
        // us for gone: the log is deleted (on POSIX the write then goes to a file
        // nobody can open any more) or cut short.
        type Interfere = fn(&Path);
        let cases: [(&str, Interfere); 2] = [
            ("deleted", |p| fs::remove_file(p).unwrap()),
            ("truncated", |p| {
                OpenOptions::new()
                    .write(true)
                    .open(p)
                    .unwrap()
                    .set_len(0)
                    .unwrap()
            }),
        ];
        for (n, (what, interfere)) in cases.into_iter().enumerate() {
            let mut armed = true;
            seam::set(move |point, p| {
                if point == seam::Point::AppendOpened && std::mem::take(&mut armed) {
                    interfere(p);
                }
            });
            let sent = t.send(updates(&b.v2, &b.update));
            seam::clear();
            sent.unwrap();
            // Noticed at once: our session is asked for everything. The record
            // alone is not written again (a log holding only it would claim
            // more than it holds): no log readers can parse holds it.
            assert_eq!(t.stats().repairs, n as u64 + 1, "{what}");
            let left = fs::read(&path).unwrap_or_default();
            assert_eq!(summarize(&left, &root(), (0, None)).records, 0, "{what}");
            assert!(
                matches!(t.recv().unwrap(), Some(Message::SnapshotRequest { .. })),
                "{what}"
            );
            t.send(snapshot(&b.v2, &b.snap2)).unwrap();
            let s = summary_of(&path);
            assert_eq!((s.records, s.base), (1, Some(b.v2.clone())), "{what}");
        }
    }

    #[test]
    fn a_container_is_checked_on_disk_right_before_the_deletion() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let dir = tmp.path().join(UPDATES).join("root");
        fs::create_dir_all(&dir).unwrap();
        let (x, c) = (dir.join("x.log"), dir.join("c.log"));
        // x left long ago; c's log starts with a snapshot that holds all of x's.
        fs::write(
            &x,
            [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
        )
        .unwrap();
        File::options()
            .write(true)
            .open(&x)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(7200))
            .unwrap();
        let container = [header("root"), record(snapshot(&b.v2, &b.snap2))].concat();
        let deltas = [header("root"), record(updates(&b.v2, &b.update))].concat();
        fs::write(&c, &container).unwrap();
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            absorb_departed: false,
            cleanup_budget: Duration::MAX,
            ..quick()
        };
        let mut a = transport(tmp.path(), "a", config);
        // Between choosing c's log and deleting x's, c rewrites its log, and the
        // new one is no container: x's stays.
        let mut armed = true;
        let target = c.clone();
        seam::set(move |point, p| {
            if point == seam::Point::ContainerCheck && p == target && std::mem::take(&mut armed) {
                replace(p, &deltas);
            }
        });
        drain(&mut a);
        drain(&mut a);
        seam::clear();
        assert!(a.stats().cleanups >= 2);
        assert!(x.exists());
        assert_eq!(a.stats().logs_removed, 0);
        // Once c's log holds x's again, x's goes.
        replace(&c, &container);
        drain(&mut a);
        assert!(!x.exists());
        assert_eq!(a.stats().logs_removed, 1);
        assert_eq!(a.last_error(), None);
    }

    #[test]
    fn summaries_go_on_where_the_last_read_stopped() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.log");
        let b = blobs();
        let doc = root();
        let snap = record(snapshot(&b.v1, &b.snap1));
        let upd = record(updates(&b.v2, &b.update));
        let read = |prev: Option<&LogSummary>| {
            summarize_log(&path, &doc, prev, u64::MAX).unwrap().unwrap()
        };
        let fields = |s: &LogSummary| {
            (
                s.generation.clone(),
                s.end,
                s.records,
                s.base.clone(),
                s.vmax.clone(),
                s.complete,
            )
        };
        fs::write(&path, [header("root"), snap.clone()].concat()).unwrap();
        let first = read(None);
        assert_eq!((first.records, first.base.clone()), (1, Some(b.v1.clone())));

        // Appended to: the same as reading it all, but only the new part is read
        // (what the cached part says is kept as it is).
        append_bytes(&path, &upd);
        let next = read(Some(&first));
        assert_eq!(fields(&next), fields(&read(None)));
        assert_eq!((next.records, next.vmax.clone()), (2, b.v2.clone()));
        let mut marked = first.clone();
        marked.base = None;
        assert_eq!(read(Some(&marked)).base, None);

        // A torn tail: not complete until the record is whole.
        append_bytes(&path, &upd[..10]);
        let torn = read(Some(&next));
        assert!(!torn.complete && torn.end == next.end && torn.records == 2);
        append_bytes(&path, &upd[10..]);
        let whole = read(Some(&torn));
        assert!(whole.complete && whole.records == 3);
        assert_eq!(fields(&whole), fields(&read(None)));

        // A new generation (even a longer one), or a log shorter than what was
        // read: read from the start.
        let rewritten = [header("root"), upd.clone(), snap.clone(), upd.clone(), upd].concat();
        fs::write(&path, rewritten).unwrap();
        let fresh = read(Some(&whole));
        assert_eq!((fresh.records, fresh.base.clone()), (4, None));
        assert_eq!(fields(&fresh), fields(&read(None)));
        let mut same_generation = whole.clone();
        same_generation.generation = fresh.generation.clone();
        let header_len = next_record(&fs::read(&path).unwrap()).unwrap().1 as u64;
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(header_len)
            .unwrap();
        let cut = read(Some(&same_generation));
        assert_eq!((cut.records, cut.end, cut.complete), (0, header_len, true));
    }

    fn requests(t: &mut DirTransport) -> usize {
        drain(t)
            .iter()
            .filter(|m| matches!(m, Message::SnapshotRequest { .. }))
            .count()
    }

    /// The snapshot requests queued for the session, taken without a `recv`.
    /// `requests` would also ask again for a log still behind once its
    /// delay passed since the first request (100 ms here, which a busy
    /// machine can take between two lines of a test).
    fn queued_requests(t: &mut DirTransport) -> usize {
        t.inbox
            .drain(..)
            .filter(|m| matches!(m, Message::SnapshotRequest { .. }))
            .count()
    }

    #[test]
    fn a_repair_is_asked_for_until_a_snapshot_arrives() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        // Deleted underneath us: the next append notices and asks for
        // everything. Its record alone is not written: it claims our whole
        // version, and a log holding only it would claim ops it lacks.
        fs::remove_file(&path).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.stats().repairs, 1);
        assert_eq!(requests(&mut t), 1);
        assert!(!path.exists());
        // That request is lost (our session failed before answering). Nothing
        // is written meanwhile, closing says the log lacks edits, and the
        // request comes again.
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert!(!path.exists());
        assert!(t.close().is_err());
        let deadline = Instant::now() + Duration::from_secs(10);
        while requests(&mut t) == 0 {
            assert!(Instant::now() < deadline, "never asked again");
            std::thread::sleep(Duration::from_millis(10));
        }
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        let s = summary_of(&path);
        assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
        assert!(t.close().is_ok());
    }

    /// Windows refuses a step on our log for a moment while another program
    /// has it open: a virus scanner or a backup that does not share it, or
    /// anyone at all once it was deleted (it stays "delete pending" under its
    /// name until they close it). The step waits for them instead of failing
    /// the link (a hub's store said its project directory failed and saved
    /// nothing until it reopened the link).
    #[cfg(windows)]
    #[test]
    fn a_log_another_program_holds_for_a_moment_is_waited_for() {
        const SHARE_READ: u32 = 0x1;
        const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());

        // Not shared for writing: appending is a sharing violation.
        let held = hold(&path, SHARE_READ);
        t.send(updates(&b.v2, &b.update)).unwrap();
        held.join().unwrap();
        assert_eq!(summary_of(&path).records, 2);
        assert_eq!(t.stats().repairs, 0);

        // Not shared for deleting: compacting, the rename onto it is refused.
        let held = hold(&path, SHARE_READ);
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        held.join().unwrap();
        let s = summary_of(&path);
        assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
        assert_eq!(t.stats().compactions, 1);

        // Deleted while open: gone once it is closed, and repaired as any
        // deleted log. (Where deleting removes the name at once, as on NTFS
        // with POSIX semantics, it is gone from the start.) What the appends
        // above asked for (compacting the log) is not what this looks at.
        t.inbox.clear();
        let held = hold(&path, SHARE_ALL);
        fs::remove_file(&path).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        held.join().unwrap();
        assert_eq!(t.stats().repairs, 1);
        // Asked for a snapshot (again 100 ms later if this runner reads
        // slowly: how often is not what this looks at).
        assert!(requests(&mut t) >= 1);
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        let s = summary_of(&path);
        assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
        assert!(t.close().is_ok());
    }

    /// Open `path` like another program that shares it as `share` says, and
    /// close it again after a moment.
    #[cfg(windows)]
    fn hold(path: &Path, share: u32) -> std::thread::JoinHandle<()> {
        hold_for(path, share, Duration::from_millis(300))
    }

    #[cfg(windows)]
    fn hold_for(path: &Path, share: u32, time: Duration) -> std::thread::JoinHandle<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(share)
            .open(path)
            .unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(time);
            drop(f);
        })
    }

    /// The same while the folder is opened again: our log is read then, and
    /// not at the next poll (a minute later in the hub, which served the
    /// project without the last edits until then). Held for longer, the
    /// folder does not say that everything came (`Hello`) before it was read,
    /// and tries again soon.
    #[cfg(windows)]
    #[test]
    fn a_log_held_for_a_moment_is_read_when_the_folder_opens() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        t.close().unwrap();
        drop(t);

        let config = DirConfig {
            poll_interval: Duration::from_secs(60),
            ..quick()
        };
        let ours = |m: &Message| matches!(m, Message::Updates { version, .. } if *version == b.v1);
        let held = hold(&path, 0);
        let got = drain(&mut transport(tmp.path(), "a", config.clone()));
        held.join().unwrap();
        assert!(got.iter().any(ours), "{} messages", got.len());

        let held = hold_for(&path, 0, TRANSIENT_WAIT + Duration::from_secs(2));
        let mut t = transport(tmp.path(), "a", config);
        assert_eq!(drain(&mut t).len(), 0);
        assert_eq!(t.notes().unread, [root()]);
        // Tried again without the wait.
        let started = Instant::now();
        t.poll();
        assert!(started.elapsed() < TRANSIENT_WAIT / 4);
        assert_eq!(t.notes().unread, [root()]);
        held.join().unwrap();
        let started = Instant::now();
        let mut got = Vec::new();
        while !matches!(got.last(), Some(Message::Hello { .. })) {
            assert!(started.elapsed() < Duration::from_secs(10), "never read");
            got.extend(drain(&mut t));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(got.iter().any(ours), "{} messages", got.len());
        assert!(t.notes().unread.is_empty());
    }

    /// Held for longer than that: the step fails as before, and its error
    /// says how long it waited.
    #[cfg(windows)]
    #[test]
    fn a_log_held_for_longer_fails_saying_how_long_it_waited() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1)
            .open(&path)
            .unwrap();
        let started = Instant::now();
        let e = t.send(updates(&b.v2, &b.update)).unwrap_err();
        assert!(started.elapsed() >= TRANSIENT_WAIT, "{e}");
        assert!(e.to_string().contains("(still refused after 2."), "{e}");
        drop(held);
    }

    /// A read-only file or a directory in the log's place refuses for good:
    /// the step fails at once, as before, without waiting.
    #[cfg(windows)]
    #[test]
    // On Windows `set_readonly(false)` only clears the read-only attribute.
    #[allow(clippy::permissions_set_readonly_false)]
    fn a_log_refused_for_good_fails_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms.clone()).unwrap();
        let started = Instant::now();
        assert!(t.send(updates(&b.v2, &b.update)).is_err());
        assert!(
            started.elapsed() < TRANSIENT_WAIT,
            "{:?}",
            started.elapsed()
        );
        perms.set_readonly(false);
        fs::set_permissions(&path, perms).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let started = Instant::now();
        assert!(t.send(snapshot(&b.v2, &b.snap2)).is_err());
        assert!(
            started.elapsed() < TRANSIENT_WAIT,
            "{:?}",
            started.elapsed()
        );
    }

    /// Whether file names in `dir` ignore case (macOS, Windows).
    fn ignores_case(dir: &Path) -> bool {
        let probe = dir.join("CaseProbe");
        fs::write(&probe, b"").unwrap();
        let r = dir.join("caseprobe").exists();
        fs::remove_file(&probe).unwrap();
        r
    }

    fn doc(id: &str) -> DocKey {
        DocKey::parse(id).unwrap()
    }

    fn updates_of(doc: &DocKey, version: &VersionVector, data: &[u8]) -> Message {
        Message::Updates {
            doc: doc.clone(),
            version: version.clone(),
            data: data.to_vec(),
        }
    }

    /// Two documents whose names differ only in case or Unicode form (two
    /// machines made such sublayers, or an earlier version did) would have
    /// one log file where file names ignore those (spec 4.1). The one
    /// written first keeps it; the other is taken and not written, on every
    /// file system (a folder copied to one that ignores case would lose one
    /// of them then).
    #[test]
    fn a_document_whose_log_would_be_another_documents_is_not_written() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        let (upper, lower) = (doc("fx/Ä"), doc("fx/ä"));
        t.send(updates_of(&upper, &b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&upper);
        let before = fs::read(&path).unwrap();
        t.send(updates_of(&lower, &b.v1, &b.snap1)).unwrap();
        t.send(Message::Snapshot {
            doc: lower.clone(),
            version: b.v2.clone(),
            data: b.snap2.clone(),
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        if !ignores_case(tmp.path()) {
            assert!(!t.log_path(&lower).exists());
        }
        assert_eq!(t.not_written(), [(lower.clone(), NotWritten::SameFiles)]);
        let notes = t.notes();
        assert!(
            notes
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("only in case")),
            "{notes:?}"
        );
        // The first goes on as before.
        t.send(updates_of(&upper, &b.v2, &b.update)).unwrap();
        assert_eq!(
            summarize(&fs::read(&path).unwrap(), &upper, (0, None)).records,
            2
        );
        // Its edits are in no file: closing says so. Forgetting it (the
        // session dropped it) leaves the other document's log alone.
        assert!(t.close().unwrap_err().is_not_written());
        t.forget(&lower);
        assert!(path.exists());
        assert!(t.not_written().is_empty());
        assert!(t.close().is_ok());
    }

    /// Where file names ignore case, a document's folder may be spelled as
    /// another document's (`updates/fx/Ä/` made first, our log of `fx/ä`
    /// went in there): the folder lists our log under that spelling. It is
    /// still ours (not set aside as damaged on the next start, and appended
    /// to), and others read it as the document its header names.
    #[test]
    fn a_log_listed_under_another_spelling_of_its_document_is_read_and_kept() {
        let tmp = tempfile::tempdir().unwrap();
        if !ignores_case(tmp.path()) {
            return;
        }
        let b = blobs();
        let lower = doc("fx/ä");
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        fs::create_dir_all(tmp.path().join(UPDATES).join("fx").join("Ä")).unwrap();
        t.send(updates_of(&lower, &b.v1, &b.snap1)).unwrap();
        drop(t);
        let listed = |dir: &Path| -> Vec<String> {
            fs::read_dir(dir.join(UPDATES).join("fx").join("Ä"))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(listed(tmp.path()), ["a.log"]);

        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates_of(&lower, &b.v2, &b.update)).unwrap();
        assert_eq!(listed(tmp.path()), ["a.log"], "nothing set aside");
        assert_eq!(t.stats().repairs, 0);
        let path = t.log_path(&lower);
        assert_eq!(
            summarize(&fs::read(&path).unwrap(), &lower, (0, None)).records,
            2
        );

        let mut reader = transport(tmp.path(), "b", quick());
        let read: Vec<DocKey> = drain(&mut reader)
            .into_iter()
            .filter_map(|m| match m {
                Message::Updates { doc, .. } => Some(doc),
                _ => None,
            })
            .collect();
        assert_eq!(read, [lower.clone(), lower]);
    }

    #[test]
    fn a_lost_compaction_request_is_asked_again_once_the_log_doubled() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let config = DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..quick()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        let path = t.log_path(&root());
        // Starts the log: nothing to compact yet. The next append asks.
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(requests(&mut t), 0);
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(requests(&mut t), 1);
        // That request is lost: not asked again on every append, but once the
        // log doubled since. Since the first update after asking, which a
        // session sends right before its answer.
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(requests(&mut t), 0);
        let asked_at = fs::metadata(&path).unwrap().len();
        loop {
            t.send(updates(&b.v2, &b.update)).unwrap();
            let doubled = fs::metadata(&path).unwrap().len() > 2 * asked_at;
            assert_eq!(requests(&mut t), usize::from(doubled));
            if doubled {
                break;
            }
        }
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(summary_of(&path).records, 1);
        assert_eq!(t.stats().compactions, 1);
    }

    /// A session answers a snapshot request (to compact our log, or to take
    /// over a departed client's) with the document's unsent edits first,
    /// then the snapshot. That update does not ask for another snapshot,
    /// although it takes the log past the compaction threshold (or doubles
    /// it since the first request): the snapshot right behind it compacts
    /// the log, and the second request would have it export a whole
    /// snapshot again (on the thread that owns the stage; one over the
    /// record limit for nothing).
    #[test]
    fn the_update_sent_before_a_snapshot_answer_asks_for_no_other() {
        use bae_model::loro::ExportMode;
        let b = blobs();
        // Our own edits, which no departed log holds.
        let ours = LoroDoc::new();
        ours.set_peer_id(77).unwrap();
        ours.get_map("m").insert("o", 1).unwrap();
        ours.commit();
        let own = updates(
            &ours.oplog_vv(),
            &ours.export(ExportMode::Snapshot).unwrap(),
        );
        let mut all = ours.oplog_vv();
        all.merge(&b.v2);
        // The document's unsent edits; only their size matters here.
        let unsent = || updates(&all, &vec![7; 4096]);
        // Requests the sends queued (no poll: a cleanup pass in between
        // would ask to take over again for the changed folder; one runs
        // every 10 minutes by default).
        let queued = |t: &mut DirTransport| {
            t.inbox
                .drain(..)
                .filter(|m| matches!(m, Message::SnapshotRequest { .. }))
                .count()
        };
        for takeover in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let config = DirConfig {
                compact_min_bytes: 1,
                compact_ratio: 1,
                inactive_after: Some(Duration::from_secs(3600)),
                cleanup_interval: Duration::ZERO,
                cleanup_budget: Duration::MAX,
                ..quick()
            };
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            // Starts our log; nothing to compact yet.
            t.send(own.clone()).unwrap();
            assert_eq!(requests(&mut t), 0);
            if takeover {
                let x = t.doc_dir(&root()).join("x.log");
                fs::write(
                    &x,
                    [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
                )
                .unwrap();
                two_hours_old(&x);
                assert_eq!(requests(&mut t), 1);
                assert_eq!(t.stats().absorb_requests, 1);
            } else {
                t.send(updates(&b.v2, &b.update)).unwrap();
                assert_eq!(requests(&mut t), 1);
            }
            t.send(unsent()).unwrap();
            assert_eq!(queued(&mut t), 0, "takeover {takeover}");
            t.send(snapshot(&all, &b.snap2)).unwrap();
            assert_eq!(t.stats().compactions, 1);
            assert_eq!(queued(&mut t), 0);
            // Compaction goes on as usual after the answer.
            let path = t.log_path(&root());
            while queued(&mut t) == 0 {
                t.send(updates(&all, &b.update)).unwrap();
                assert!(fs::metadata(&path).unwrap().len() < 1 << 20);
            }
            assert!(t.close().is_ok());
        }
    }

    /// The first scan may miss our own log (a listing that failed on a network
    /// hiccup). It may hold edits nobody saved, or the only copy of a departed
    /// client's ops (§4.7): a write before the next poll reads it back first
    /// instead of replacing it.
    #[test]
    fn an_own_log_the_first_scan_missed_is_read_back_before_writing() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        t.send(updates(&b.v2, &b.update)).unwrap();
        let path = t.log_path(&root());
        drop(t);
        let before = fs::read(&path).unwrap();
        let doc_dir = path.parent().unwrap().to_owned();
        let aside = tmp.path().join("aside");
        fs::rename(&doc_dir, &aside).unwrap();
        let config = DirConfig {
            poll_interval: Duration::from_secs(3600),
            ..quick()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        fs::rename(&aside, &doc_dir).unwrap();
        // Our session's snapshot lacks what the log holds: appended, and the
        // log's records reach the session.
        t.send(snapshot(&b.v1, &b.snap1)).unwrap();
        let after = fs::read(&path).unwrap();
        assert!(after.len() > before.len() && after.starts_with(&before));
        assert_eq!(t.stats().snapshots_appended, 1);
        assert_eq!(t.stats().compactions, 0);
        let read_back = drain(&mut t);
        assert!(
            read_back
                .iter()
                .any(|m| matches!(m, Message::Updates { version, .. } if *version == b.v2)),
            "{read_back:?}"
        );
        // An update is appended after it too.
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(summary_of(&path).records, 3);
        assert_eq!(t.stats().repairs, 0);
    }

    /// Running clients rewrite their presence file every few seconds; the
    /// cleanup takes it as a sign of life. A client whose own clock runs days
    /// ahead must not take those files for a day old and delete them.
    #[test]
    fn presence_files_are_collected_by_the_file_servers_clock() {
        let tmp = tempfile::tempdir().unwrap();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        let heartbeat = tmp.path().join(PRESENCE).join("r.presence");
        let motion = heartbeat.with_extension("live");
        let orphan = heartbeat.with_file_name("orphan.live");
        let fresh = heartbeat.with_file_name("fresh.live");
        let active = heartbeat.with_file_name("active.live");
        let active_link = transport(tmp.path(), "active", quick());
        for path in [&motion, &orphan, &fresh, &active] {
            fs::write(path, b"slots").unwrap();
        }
        fs::write(&heartbeat, b"written just now").unwrap();
        seam::set_clock_ahead(Duration::from_secs(2 * 24 * 3600));
        drain(&mut t);
        assert!(heartbeat.exists() && motion.exists() && orphan.exists());
        // One that is a day old on the server's clock too goes.
        for path in [&heartbeat, &orphan, &active] {
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(25 * 3600))
                .unwrap();
        }
        let mut reader =
            DirTransport::open_read_only(tmp.path(), ClientId::new("reader").unwrap(), quick())
                .unwrap();
        drain(&mut reader);
        assert!(heartbeat.exists() && motion.exists() && orphan.exists());
        drain(&mut t);
        seam::set_clock_ahead(Duration::ZERO);
        assert!(!heartbeat.exists() && !motion.exists() && !orphan.exists());
        assert!(fresh.exists() && active.exists());
        drop(active_link);
        drain(&mut t);
        assert!(!active.exists());
    }

    /// Two cleaners in one pass each, interleaved: b's whole pass runs while a
    /// is about to check the container it chose, so both act on summaries taken
    /// before either deleted anything. Of two departed logs holding exactly the
    /// same, only the one with the smaller ID goes (rule 4).
    #[test]
    fn two_cleaners_at_once_remove_only_one_of_two_equal_logs() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let dir = tmp.path().join(UPDATES).join("root");
        fs::create_dir_all(&dir).unwrap();
        let same = [header("root"), record(snapshot(&b.v2, &b.snap2))].concat();
        let (x, y) = (dir.join("x.log"), dir.join("y.log"));
        for path in [&x, &y] {
            fs::write(path, &same).unwrap();
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(7200))
                .unwrap();
        }
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            absorb_departed: false,
            cleanup_budget: Duration::MAX,
            ..quick()
        };
        let mut a = transport(tmp.path(), "a", config.clone());
        let other = Rc::new(RefCell::new(transport(tmp.path(), "b", config)));
        let mut armed = true;
        let hooked = other.clone();
        seam::set(move |point, _| {
            if point == seam::Point::ContainerCheck && std::mem::take(&mut armed) {
                drain(&mut hooked.borrow_mut());
            }
        });
        drain(&mut a);
        drain(&mut a);
        seam::clear();
        let other = other.borrow();
        assert!(!x.exists() && y.exists());
        // b deleted x in the middle of a's pass; a, which had chosen x too,
        // found it gone, and neither took y.
        assert_eq!((a.stats().logs_removed, other.stats().logs_removed), (0, 1));
        assert_eq!((a.last_error(), other.last_error()), (None, None));
    }

    fn doc_record(doc: &DocKey, snapshot: bool, version: &VersionVector, data: &[u8]) -> Vec<u8> {
        let (doc, version, data) = (doc.clone(), version.clone(), data.to_vec());
        record(if snapshot {
            Message::Snapshot { doc, version, data }
        } else {
            Message::Updates { doc, version, data }
        })
    }

    fn two_hours_old(path: &Path) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(7200))
            .unwrap();
    }

    /// A first pass over many documents reads every log a departed client
    /// left from its start: one poll must not do all of that (it holds up the
    /// transport). With no time at all, each poll reads one log or checks one
    /// container, and the pass goes on where it stopped: nothing is read twice.
    #[test]
    fn a_pass_over_many_documents_is_split() {
        const N: usize = 6;
        let b = blobs();
        let docs: Vec<DocKey> = (0..N)
            .map(|i| DocKey::parse(&format!("layer{i}")).unwrap())
            .collect();
        // x left long ago; c's logs hold all of x's.
        let folder = || {
            let tmp = tempfile::tempdir().unwrap();
            for doc in &docs {
                let dir = tmp.path().join(UPDATES).join(doc.as_str());
                fs::create_dir_all(&dir).unwrap();
                let x = dir.join("x.log");
                let held = doc_record(doc, false, &b.v1, &b.snap1);
                fs::write(&x, [header(doc.as_str()), held].concat()).unwrap();
                two_hours_old(&x);
                let container = doc_record(doc, true, &b.v2, &b.snap2);
                fs::write(
                    dir.join("c.log"),
                    [header(doc.as_str()), container].concat(),
                )
                .unwrap();
            }
            tmp
        };
        let config = |budget| DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            absorb_departed: false,
            cleanup_budget: budget,
            ..quick()
        };

        // Without a time limit, one poll does it all.
        let tmp = folder();
        let mut a = transport(tmp.path(), "a", config(Duration::MAX));
        a.poll();
        a.poll();
        assert_eq!(a.stats().logs_removed, N as u64);
        assert_eq!(a.stats().cleanup_slices, 1);

        let tmp = folder();
        let mut a = transport(tmp.path(), "a", config(Duration::ZERO));
        a.poll();
        let mut removed = vec![0];
        while a.stats().logs_removed < N as u64 {
            a.poll();
            removed.push(a.stats().logs_removed);
            assert!(removed.len() < 10 * N, "{removed:?}");
        }
        assert!(removed.windows(2).all(|w| w[1] - w[0] <= 1), "{removed:?}");
        let stats = a.stats().clone();
        assert_eq!(stats.cleanups, 1, "{stats:?}");
        assert!(stats.cleanup_slices >= 2 * N as u64, "{stats:?}");
        // Each log once, and each container once more right before the
        // deletion (its header and what was appended since).
        assert_eq!(stats.cleanup_reads, 3 * N as u64, "{stats:?}");
        assert!(a.pass.is_none());
        for doc in &docs {
            assert!(
                !tmp.path()
                    .join(UPDATES)
                    .join(doc.as_str())
                    .join("x.log")
                    .exists()
            );
        }
        assert_eq!(a.last_error(), None);
    }

    /// An activity whose clock stands still until the test moves it on
    /// ([`Activity::advance`]): whether 200 ms of quiet passed does not
    /// depend on how fast the machine writes the files in between.
    fn quiet_clock() -> Activity {
        let activity = Activity::new();
        activity.set_clock(Instant::now());
        activity
    }

    /// A config that compacts at once, with `activity`: a log over
    /// `over` bytes waits for 200 ms of quiet, or `max` at the latest.
    fn deferring(activity: &Activity, over: u64, max: Duration) -> DirConfig {
        DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            activity: Some(activity.clone()),
            defer_exports_over: over,
            quiet_before_export: Duration::from_millis(200),
            max_export_delay: max,
            ..quick()
        }
    }

    /// #1110: the snapshot to compact a large log with is exported by the
    /// session on the app's UI thread, which can take a second or more; it
    /// is not urgent, so while the app is busy (input, playback) it is not
    /// asked for, and it is once the app was quiet for a while. The compaction
    /// then happens as before.
    #[test]
    fn a_large_compaction_waits_until_the_app_is_quiet() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let activity = quiet_clock();
        let mut t = transport(
            tmp.path(),
            "a",
            deferring(&activity, 0, Duration::from_secs(60)),
        );
        drain(&mut t);
        activity.touch();
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        assert_eq!(requests(&mut t), 0, "busy: not asked yet");
        assert_eq!(t.stats().exports_deferred, 1);
        for _ in 0..6 {
            activity.advance(Duration::from_millis(50));
            activity.touch();
            assert_eq!(requests(&mut t), 0, "still busy");
        }
        activity.advance(Duration::from_millis(199));
        assert_eq!(requests(&mut t), 0, "not quiet long enough");
        activity.advance(Duration::from_millis(1));
        assert_eq!(requests(&mut t), 1, "asked once quiet");
        activity.advance(Duration::from_secs(10));
        assert_eq!(requests(&mut t), 0, "once");
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(t.stats().compactions, 1);
        assert!(t.close().is_ok());
    }

    /// An app that never stops being busy still gets its log compacted:
    /// `max_export_delay` after the snapshot was first wanted.
    #[test]
    fn a_deferred_compaction_waits_no_longer_than_the_delay() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let activity = quiet_clock();
        let max = Duration::from_millis(300);
        let mut t = transport(tmp.path(), "a", deferring(&activity, 0, max));
        drain(&mut t);
        activity.touch();
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        // Busy every 20 ms: asked when the 15th step reaches 300 ms.
        for step in 1..=15 {
            activity.advance(Duration::from_millis(20));
            activity.touch();
            assert_eq!(
                requests(&mut t),
                usize::from(step == 15),
                "at {} ms",
                step * 20
            );
        }
    }

    /// Only large logs wait: one under `defer_exports_over` asks at once, as
    /// does every log without an `activity` (the hub's).
    #[test]
    fn a_small_log_or_no_activity_asks_at_once() {
        let b = blobs();
        let activity = Activity::new();
        activity.touch();
        for config in [
            deferring(&activity, 1 << 30, Duration::from_secs(60)),
            DirConfig {
                compact_min_bytes: 1,
                compact_ratio: 1,
                ..quick()
            },
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            t.send(updates(&b.v1, &b.snap1)).unwrap();
            t.send(updates(&b.v1, &b.snap1)).unwrap();
            assert_eq!(requests(&mut t), 1);
            assert_eq!(t.stats().exports_deferred, 0);
        }
    }

    /// A repair cannot wait (our log lacks edits until it is rewritten): its
    /// snapshot is asked for at once while the app is busy, and replaces a
    /// compaction that was waiting.
    #[test]
    fn a_repair_is_asked_for_at_once_while_busy() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let activity = quiet_clock();
        let mut t = transport(
            tmp.path(),
            "a",
            deferring(&activity, 0, Duration::from_secs(60)),
        );
        drain(&mut t);
        activity.touch();
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        assert_eq!(t.stats().exports_deferred, 1);
        fs::remove_file(t.log_path(&root())).unwrap();
        activity.touch();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        assert_eq!(queued_requests(&mut t), 1, "the repair, at once");
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert!(t.not_written().is_empty());
        activity.advance(Duration::from_millis(250));
        assert_eq!(requests(&mut t), 0, "the compaction no longer waits");
    }

    /// Taking a departed client's log over waits too: the pass decides, the
    /// snapshot is asked for once the app is quiet.
    #[test]
    fn a_large_takeover_waits_until_the_app_is_quiet() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let x = tmp.path().join(UPDATES).join("root").join("x.log");
        fs::create_dir_all(x.parent().unwrap()).unwrap();
        fs::write(
            &x,
            [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
        )
        .unwrap();
        two_hours_old(&x);
        let activity = quiet_clock();
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            cleanup_budget: Duration::MAX,
            ..deferring(&activity, 0, Duration::from_secs(60))
        };
        let mut t = transport(tmp.path(), "a", config);
        activity.touch();
        t.poll();
        t.inbox.clear();
        activity.touch();
        t.poll();
        assert_eq!(t.stats().absorb_requests, 1, "the pass took it on");
        assert_eq!(t.stats().exports_deferred, 1);
        assert_eq!(queued_requests(&mut t), 0, "busy: not asked yet");
        activity.advance(Duration::from_millis(250));
        assert_eq!(requests(&mut t), 1, "asked once quiet");
    }

    /// Our session answers all snapshot requests of one pump at once, each a
    /// whole snapshot exported on the thread that owns the stage: a pass asks
    /// for one document to take over (`absorb_per_pass`), the next for the
    /// next, and in the end every departed log goes.
    #[test]
    fn departed_logs_are_taken_over_one_document_per_pass() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let docs = [DocKey::parse("anim/a").unwrap(), root()];
        for doc in &docs {
            let dir = tmp.path().join(UPDATES).join(doc.as_str());
            fs::create_dir_all(&dir).unwrap();
            let x = dir.join("x.log");
            let deltas = doc_record(doc, false, &b.v1, &b.snap1);
            fs::write(&x, [header(doc.as_str()), deltas].concat()).unwrap();
            two_hours_old(&x);
        }
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            cleanup_budget: Duration::MAX,
            ..quick()
        };
        assert!(config.absorb_departed && config.absorb_per_pass == 1);
        let mut a = transport(tmp.path(), "a", config);
        a.poll();
        a.inbox.clear();
        // What one pass asks our session for.
        let asked = |a: &mut DirTransport| -> Vec<DocKey> {
            a.poll();
            a.inbox
                .drain(..)
                .filter_map(|m| match m {
                    Message::SnapshotRequest { doc } => Some(doc),
                    _ => None,
                })
                .collect()
        };
        let first = asked(&mut a);
        assert_eq!(first.len(), 1, "{first:?}");
        let second = asked(&mut a);
        assert_eq!(second.len(), 1, "{second:?}");
        assert_ne!(first, second);
        // Each asked once, while the folder does not change.
        assert!(asked(&mut a).is_empty());
        assert_eq!(a.stats().absorb_requests, 2);
        // The answers make our logs hold x's, and the next pass deletes them.
        for doc in first.into_iter().chain(second) {
            a.send(Message::Snapshot {
                doc,
                version: b.v2.clone(),
                data: b.snap2.clone(),
            })
            .unwrap();
        }
        a.poll();
        assert_eq!(a.stats().logs_removed, 2);
        for doc in &docs {
            assert!(
                !tmp.path()
                    .join(UPDATES)
                    .join(doc.as_str())
                    .join("x.log")
                    .exists()
            );
        }
    }

    /// A large log is not read in one go either: a chunk at a time, each read
    /// going on where the last stopped (a record larger than a chunk is read
    /// whole), with the same result as reading it all.
    #[test]
    fn summaries_are_read_a_chunk_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.log");
        let b = blobs();
        let doc = root();
        let mut bytes = [header("root"), record(snapshot(&b.v1, &b.snap1))].concat();
        for _ in 0..5 {
            bytes.extend(record(updates(&b.v2, &b.update)));
        }
        fs::write(&path, &bytes).unwrap();
        let fields = |s: &LogSummary| {
            (
                s.generation.clone(),
                s.end,
                s.records,
                s.base.clone(),
                s.vmax.clone(),
                s.complete,
                s.partial,
            )
        };
        let whole = summarize_log(&path, &doc, None, u64::MAX).unwrap().unwrap();
        assert!(whole.complete && !whole.partial && whole.records == 6);
        // Every record is larger than 16 bytes.
        let mut s = summarize_log(&path, &doc, None, 16).unwrap().unwrap();
        let mut reads = 1;
        while s.partial {
            assert!(!s.complete);
            s = summarize_log(&path, &doc, Some(&s), 16).unwrap().unwrap();
            reads += 1;
            assert!(reads <= 7, "no progress");
        }
        assert_eq!(reads, 7, "one record per read");
        assert_eq!(fields(&s), fields(&whole));
    }

    /// A chunked read that stops at a record that is not intact (bit rot,
    /// zeroed blocks after a NAS crash) with more of the log after it, or at a
    /// header this build cannot use, ends the summary there, not complete:
    /// every later read would start and stop at the same place.
    #[test]
    fn a_chunked_summary_ends_at_a_corrupt_record_or_header() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.log");
        let b = blobs();
        let doc = root();
        let intact = [header("root"), record(snapshot(&b.v1, &b.snap1))].concat();
        let mut bad = record(updates(&b.v2, &b.update));
        bad[RECORD_HEADER] ^= 1;
        let mut bytes = [intact.clone(), bad].concat();
        for _ in 0..8 {
            bytes.extend(record(updates(&b.v2, &b.update)));
        }
        fs::write(&path, &bytes).unwrap();
        // One record per read, then a few per read.
        for max_read in [16, 300] {
            let mut s = summarize_log(&path, &doc, None, max_read).unwrap().unwrap();
            let mut reads = 1;
            while s.partial {
                s = summarize_log(&path, &doc, Some(&s), max_read)
                    .unwrap()
                    .unwrap();
                reads += 1;
                assert!(reads <= 5, "no progress at {}", s.end);
            }
            assert_eq!(s.end, intact.len() as u64);
            assert_eq!(s.records, 1);
            assert!(!s.complete);
            // Read again once the log changed: from the same place, and
            // final at once.
            append_bytes(&path, &record(updates(&b.v2, &b.update)));
            let again = summarize_log(&path, &doc, Some(&s), max_read)
                .unwrap()
                .unwrap();
            assert!(!again.partial && !again.complete);
            assert_eq!(again.end, s.end);
        }

        // No usable header (garbage, a newer format): there is nothing to go
        // on from.
        for head in [
            encode_record(b"not a header", MAX_RECORD).unwrap(),
            newer_header("root"),
        ] {
            let mut bytes = head;
            for _ in 0..8 {
                bytes.extend(record(updates(&b.v2, &b.update)));
            }
            fs::write(&path, &bytes).unwrap();
            let s = summarize_log(&path, &doc, None, 16).unwrap().unwrap();
            assert!(!s.partial && !s.complete && s.generation.is_none());
        }
    }

    /// A departed client's log with a corrupt record followed by more than one
    /// chunk (`SUMMARY_CHUNK`), or a large one of a newer format, is not
    /// deleted, and the pass goes on to the other documents: it used to read
    /// the same chunk over and over, so the pass never ended (and with no time
    /// limit, `poll` never returned).
    #[test]
    fn a_corrupt_departed_log_does_not_stall_the_cleanup() {
        let b = blobs();
        let big = || -> Vec<u8> {
            let filler = encode_record(&vec![7u8; 1 << 20], MAX_RECORD).unwrap();
            filler.repeat(usize::try_from(SUMMARY_CHUNK >> 20).unwrap() + 2)
        };
        let folder = || {
            let tmp = tempfile::tempdir().unwrap();
            for name in ["anim/a", "anim/b", "root"] {
                let doc = DocKey::parse(name).unwrap();
                let dir = tmp.path().join(UPDATES).join(name);
                fs::create_dir_all(&dir).unwrap();
                let held = doc_record(&doc, false, &b.v1, &b.snap1);
                let x = match name {
                    "anim/a" => {
                        let mut bad = held.clone();
                        bad[RECORD_HEADER] ^= 1;
                        [header(name), held, bad, big()].concat()
                    }
                    "anim/b" => [newer_header(name), held, big()].concat(),
                    _ => [header(name), held].concat(),
                };
                let x_path = dir.join("x.log");
                fs::write(&x_path, x).unwrap();
                two_hours_old(&x_path);
                let container = doc_record(&doc, true, &b.v2, &b.snap2);
                fs::write(dir.join("c.log"), [header(name), container].concat()).unwrap();
            }
            tmp
        };
        let config = |budget| DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            absorb_departed: false,
            cleanup_budget: budget,
            ..quick()
        };
        let done = |tmp: &Path, a: &DirTransport| {
            a.pass.is_none() && a.stats().cleanups >= 1 && a.stats().logs_removed == 1 && {
                let x = |doc: &str| tmp.join(UPDATES).join(doc).join("x.log").exists();
                !x("root") && x("anim/a") && x("anim/b")
            }
        };

        let tmp = folder();
        let mut a = transport(tmp.path(), "a", config(Duration::from_millis(20)));
        let mut polls = 0;
        while !done(tmp.path(), &a) {
            a.poll();
            polls += 1;
            assert!(polls < 50, "{:?}", a.stats());
        }

        // No time limit: one poll does the whole pass, and returns.
        let tmp = folder();
        let path = tmp.path().to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut a = transport(&path, "a", config(Duration::MAX));
            a.poll();
            a.poll();
            let _ = tx.send(a);
        });
        let a = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the cleanup pass never ended");
        assert!(done(tmp.path(), &a), "{:?}", a.stats());
    }

    /// A header of the next format version, with a field this build does not
    /// know.
    fn newer_header(doc: &str) -> Vec<u8> {
        let json = format!(
            r#"{{"format":"{LOG_FORMAT}","version":{},"doc":"{doc}","client":"a","generation":"{}","compression":"zstd"}}"#,
            LOG_VERSION + 1,
            new_generation()
        );
        encode_record(json.as_bytes(), MAX_HEADER).unwrap()
    }

    fn corrupt_files(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains("corrupt"))
            .collect()
    }

    /// Since §4.7 our own log may be all that holds some ops (those of logs
    /// deleted because it held them). An older build running as the same
    /// client (a downgrade) must not make them vanish: a log of a newer format
    /// version is not renamed aside, rewritten or appended to, and nothing is
    /// written for that document.
    #[test]
    fn an_own_log_of_a_newer_format_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let dir = tmp.path().join(UPDATES).join("root");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.log");
        // Its records may not even be framed like ours.
        let bytes = [newer_header("root"), b"\x01future framing".to_vec()].concat();
        fs::write(&path, &bytes).unwrap();
        let mut t = transport(tmp.path(), "a", quick());
        assert!(t.not_written().is_empty(), "known after the first scan");
        let seq = t.notes_seq();
        let read = drain(&mut t);
        assert!(corrupt_files(&dir).is_empty());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(
            t.last_error().is_some_and(|e| e.contains("newer version")),
            "{:?}",
            t.last_error()
        );
        // Listed for the hub and the app (`Transport::notes`).
        let newer = [(
            DocKey::parse("root").unwrap(),
            NotWritten::NewerFormat {
                version: u64::from(LOG_VERSION) + 1,
            },
        )];
        assert_eq!(t.not_written(), newer);
        assert_ne!(t.notes_seq(), seq);
        let notes = t.notes();
        assert_eq!(notes.not_written, newer);
        assert_eq!(notes.last_error.as_deref(), t.last_error());
        assert!(
            !read
                .iter()
                .any(|m| matches!(m, Message::Updates { .. } | Message::Snapshot { .. })),
            "{read:?}"
        );
        // Edits and snapshots (compaction, taking over) are not written, and
        // no repair is asked for.
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(corrupt_files(&dir).is_empty());
        assert_eq!(t.stats().records_written, 0);
        assert_eq!(requests(&mut t), 0);
        // Closing says the edits were not written.
        let e = t.close().unwrap_err();
        assert!(e.to_string().contains("newer version"), "{e}");
        assert!(e.is_not_written(), "{e:?}");
        // Other documents are written as usual.
        let other = DocKey::parse("anim/a").unwrap();
        t.send(Message::Updates {
            doc: other.clone(),
            version: b.v1.clone(),
            data: b.snap1.clone(),
        })
        .unwrap();
        assert_eq!(summary_of_doc(&t.log_path(&other), &other).records, 1);
    }

    fn summary_of_doc(path: &Path, doc: &DocKey) -> LogSummary {
        summarize(&fs::read(path).unwrap(), doc, (0, None))
    }

    /// A newer build replaced our log while we ran (locks that do not work):
    /// the repair that follows does not write over it.
    #[test]
    fn a_newer_log_that_appears_underneath_us_is_not_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        let newer = [newer_header("root"), b"whatever it holds".to_vec()].concat();
        replace(&path, &newer);
        // Noticed as a log replaced underneath us: the session is asked for a
        // snapshot to rewrite it with, and that is refused.
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert!(requests(&mut t) >= 1);
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), newer);
        assert!(t.close().unwrap_err().is_not_written());
        // From then on nothing is written for it, and nothing is asked for.
        t.send(updates(&b.v2, &b.update)).unwrap();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), newer);
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(requests(&mut t), 0);
        assert!(t.close().is_err());
    }

    /// A newer build replaced our log while we ran, and the snapshot to
    /// rewrite it with (asked for once the next update found it replaced)
    /// finds that log: no read or write failed, so `send` returns no error,
    /// as when such a log is found before writing, and closing fails with
    /// the error for edits not written. Behind a `ThreadedTransport`, whose
    /// `close` returns the first error it met, that used to be the send's
    /// plain I/O error: the hub reported a newer log found by its last
    /// writes at unload as its project directory failing (a disk to check),
    /// and a running link ended.
    #[test]
    fn a_newer_log_a_write_finds_is_not_a_failed_write() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut dir = transport(tmp.path(), "a", quick());
        drain(&mut dir);
        dir.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = dir.log_path(&root());
        let newer = [newer_header("root"), b"whatever it holds".to_vec()].concat();
        replace(&path, &newer);
        dir.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(queued_requests(&mut dir), 1);
        let mut t = crate::ThreadedTransport::spawn(dir, Duration::from_millis(1), || {});
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        let e = t.close().unwrap_err();
        assert!(e.is_not_written(), "{e:?}");
        assert!(e.to_string().contains(NEWER_LOG), "{e}");
        assert_eq!(fs::read(&path).unwrap(), newer);
    }

    /// The same for an update: we have no log of the document when `send`
    /// looks before writing, and a log of a newer format appears in its
    /// place before the first write of it (a newer build running as this
    /// client where locks do not work), which finds it. `send` returns no
    /// error (behind a `ThreadedTransport` one would end the link, and its
    /// `close` would return it rather than the not-written error), the
    /// document is listed as of a newer format, nothing more is written or
    /// asked for, closing fails with the not-written error, and the newer
    /// log is left alone.
    #[test]
    fn a_newer_log_the_first_update_finds_is_not_a_failed_write() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        let path = t.log_path(&root());
        assert!(!path.exists());
        let newer = [newer_header("root"), b"whatever it holds".to_vec()].concat();
        let mut armed = Some(newer.clone());
        seam::set(move |point, p| {
            if point == seam::Point::FreshWrite
                && let Some(newer) = armed.take()
            {
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, newer).unwrap();
            }
        });
        let sent = t.send(updates(&b.v1, &b.snap1));
        seam::clear();
        sent.unwrap();
        assert_eq!(
            t.not_written(),
            [(
                root(),
                NotWritten::NewerFormat {
                    version: u64::from(LOG_VERSION) + 1
                }
            )]
        );
        assert_eq!(queued_requests(&mut t), 0);
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.stats().records_written, 0);
        let e = t.close().unwrap_err();
        assert!(e.is_not_written(), "{e:?}");
        assert!(e.to_string().contains(NEWER_LOG), "{e}");
        assert_eq!(fs::read(&path).unwrap(), newer);
    }

    /// A record this build cannot read in our own log (a newer version's
    /// message type) may hold ops `vmax` does not know of: such a log is only
    /// appended to, never replaced by a snapshot.
    #[test]
    fn own_records_this_build_cannot_read_are_not_compacted_away() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let dir = tmp.path().join(UPDATES).join("root");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.log");
        let before = [
            header("root"),
            record(updates(&b.v1, &b.snap1)),
            encode_record(&[0x7f, 1, 2, 3], MAX_RECORD).unwrap(),
        ]
        .concat();
        fs::write(&path, &before).unwrap();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        // Holds everything this build can see in the log, but not the record
        // it cannot read.
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        let after = fs::read(&path).unwrap();
        assert!(after.len() > before.len() && after.starts_with(&before));
        assert_eq!(t.stats().compactions, 0);
        assert_eq!(t.stats().snapshots_appended, 1);
        assert_eq!(t.last_error(), None);
    }

    /// The cleanup never deletes a log it cannot fully read, a newer format's
    /// included, even where it would delete an older one.
    #[test]
    fn departed_logs_of_a_newer_format_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let anim = DocKey::parse("anim/a").unwrap();
        for (doc, x_header) in [
            (root(), header("root")),
            (anim.clone(), newer_header("anim/a")),
        ] {
            let dir = tmp.path().join(UPDATES).join(doc.as_str());
            fs::create_dir_all(&dir).unwrap();
            let x = dir.join("x.log");
            let held = doc_record(&doc, false, &b.v1, &b.snap1);
            fs::write(&x, [x_header, held].concat()).unwrap();
            two_hours_old(&x);
            let container = doc_record(&doc, true, &b.v2, &b.snap2);
            fs::write(
                dir.join("c.log"),
                [header(doc.as_str()), container].concat(),
            )
            .unwrap();
        }
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            cleanup_budget: Duration::MAX,
            ..quick()
        };
        let mut a = transport(tmp.path(), "a", config);
        for _ in 0..3 {
            drain(&mut a);
        }
        assert_eq!(a.stats().logs_removed, 1);
        assert!(!tmp.path().join(UPDATES).join("root/x.log").exists());
        assert!(tmp.path().join(UPDATES).join("anim/a/x.log").exists());
        // Nor is it taken over (our session could not hold what it cannot read).
        assert_eq!(a.stats().absorb_requests, 0);
    }

    /// The record limit of the tests below (`DirConfig::record_limit`; 1 GiB
    /// for real).
    const LIMIT: usize = 64 << 10;

    fn limited() -> DirConfig {
        DirConfig {
            record_limit: LIMIT,
            ..quick()
        }
    }

    /// A message whose payload is `size` bytes of filler: what the transport
    /// does with one only depends on its size.
    fn filler(is_snapshot: bool, version: &VersionVector, size: usize) -> Message {
        let data = vec![7u8; size];
        if is_snapshot {
            snapshot(version, &data)
        } else {
            updates(version, &data)
        }
    }

    /// `v` and one op more (of a peer of its own): the version of an update
    /// holding something our log does not.
    fn beyond(v: &VersionVector) -> VersionVector {
        let other = LoroDoc::new();
        other.get_map("m").insert("c", 3).unwrap();
        other.commit();
        let mut more = v.clone();
        more.merge(&other.oplog_vv());
        more
    }

    /// The largest record payload in any log under `updates/` and presence
    /// file under `presence/` (0 if there is none). Not other files: our
    /// lock file is locked over its whole range on Windows, where another
    /// handle cannot read it.
    fn largest_record(project: &Path) -> usize {
        let files = [
            walk(&project.join(UPDATES), LOG_EXT),
            walk(&project.join(PRESENCE), PRESENCE_EXT),
        ]
        .concat();
        files
            .iter()
            .flat_map(|(.., path)| {
                let bytes = fs::read(path).unwrap();
                let (records, _) = parse_records(&bytes);
                records.into_iter().map(<[u8]>::len).collect::<Vec<_>>()
            })
            .max()
            .unwrap_or(0)
    }

    /// An update larger than a log record is not written: readers would stop
    /// at it and its owner would cut it off. The log now lacks its edits,
    /// and the snapshot that could rewrite it holds them all, so it does not
    /// fit either: none is asked for (the session would export it as a
    /// whole, on the thread that owns the stage, for nothing), and the
    /// document is listed as too large at once (`notes_seq` moves, so a
    /// `ThreadedTransport` copies the notes); closing fails. Updates
    /// meanwhile are not appended. A snapshot that fits after all (one
    /// already on its way) still rewrites the log. It used to ask for that
    /// snapshot and list the document as being rewritten until it came and
    /// did not fit (`TooLarge` then, after a second whole export).
    #[test]
    fn an_update_over_the_record_limit_makes_the_document_too_large_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", limited());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        let before = fs::read(&path).unwrap();
        let seq = t.notes_seq();
        let big = filler(false, &b.v2, LIMIT);
        let size = big.encoded_len() as u64;
        assert!(size > LIMIT as u64);
        t.send(big).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before, "not written");
        assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
        assert_ne!(t.notes_seq(), seq);
        assert_eq!(queued_requests(&mut t), 0, "no snapshot asked for");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(requests(&mut t), 0, "nor later");
        assert_eq!(t.stats().oversized_updates, 1);
        assert_eq!(t.stats().repairs, 0);
        assert!(
            t.last_error()
                .is_some_and(|e| e.contains("larger than a log record")),
            "{:?}",
            t.last_error()
        );
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(t.close().unwrap_err().is_not_written());

        // A snapshot that fits after all.
        let seq = t.notes_seq();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert!(t.not_written().is_empty());
        assert_ne!(t.notes_seq(), seq, "the change reaches the notes");
        let s = summary_of(&path);
        assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
        assert!(t.close().is_ok());
        assert_eq!(t.stats().oversized_updates, 1);
        assert!(largest_record(tmp.path()) <= LIMIT);
    }

    /// An update larger than a log record that holds only ops our log
    /// holds already: a session sends again, together, what it sent before
    /// the folder's answer to its `Hello` came (an answer built before
    /// those writes, see `SyncSession`'s `Hello` handling). Nothing is
    /// missing: nothing is written, nothing is asked for and the document
    /// is not listed. It used to be rewritten from a snapshot (listed as
    /// being rewritten, and for good as too large when the snapshot did
    /// not fit either), although the log held everything. One that holds
    /// something new makes the document too large (no repair is asked for:
    /// its snapshot holds that update too, so it does not fit either; one
    /// used to be asked for).
    #[test]
    fn an_update_over_the_limit_the_log_already_holds_is_not_rewritten() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", limited());
        drain(&mut t);
        t.send(filler(false, &b.v1, 40 << 10)).unwrap();
        t.send(filler(false, &b.v2, 40 << 10)).unwrap();
        let path = t.log_path(&root());
        let before = fs::read(&path).unwrap();
        let seq = t.notes_seq();
        t.send(filler(false, &b.v2, 80 << 10)).unwrap();
        assert!(t.not_written().is_empty());
        assert_eq!(t.notes_seq(), seq);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(queued_requests(&mut t), 0);
        assert_eq!(t.stats().oversized_updates, 0);
        assert!(t.close().is_ok());

        let new = filler(false, &beyond(&b.v2), 80 << 10);
        let size = new.encoded_len() as u64;
        t.send(new).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
        assert_eq!(queued_requests(&mut t), 0);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(t.close().is_err());
    }

    /// Our log was deleted underneath us, so the next edit asks for a
    /// snapshot to rewrite it with, and that snapshot is larger than a log
    /// record: it is not written and no error ends the link, but the
    /// document is listed as too large (with the snapshot's size), closing
    /// fails, nothing more is written for it (the log would have a gap) and
    /// no snapshot is asked for again. Another snapshot over the limit (an
    /// answer to a request asked again before the first one came) keeps it
    /// too large, with the new size. One that fits after all still rewrites
    /// the log. Each change moves `notes_seq` (a `ThreadedTransport` copies
    /// the notes only then), also those that set no `last_error`.
    #[test]
    fn a_repair_snapshot_over_the_record_limit_is_reported_too_large() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut t = transport(tmp.path(), "a", limited());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        fs::remove_file(&path).unwrap();
        let seq = t.notes_seq();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.stats().repairs, 1);
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        assert_ne!(t.notes_seq(), seq, "a deleted log reaches the notes");
        assert_eq!(queued_requests(&mut t), 1);

        let big = filler(true, &b.v2, LIMIT);
        let size = big.encoded_len() as u64;
        let seq = t.notes_seq();
        t.send(big).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
        assert!(t.not_compacted().is_empty());
        assert_ne!(t.notes_seq(), seq);
        let e = t.close().unwrap_err();
        assert!(e.to_string().contains("larger than a log record"), "{e}");
        assert!(e.is_not_written(), "{e:?}");
        // A log still behind would ask again, with no answer, 100 ms,
        // 200 ms and 400 ms after its first request (`Repair::Soon`).
        // Looked for once more after the 800 ms, however few times a busy
        // machine ran the loop.
        let until = Instant::now() + Duration::from_millis(800);
        loop {
            t.send(updates(&b.v2, &b.update)).unwrap();
            assert_eq!(requests(&mut t), 0);
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!path.exists());
        assert_eq!(t.stats().records_written, 1);
        assert_eq!(largest_record(tmp.path()), 0, "nothing written at all");

        let bigger = filler(true, &b.v2, LIMIT + 1);
        let size = bigger.encoded_len() as u64;
        t.send(bigger).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
        assert!(t.not_compacted().is_empty());
        assert!(
            t.last_error()
                .is_some_and(|e| e.contains("edits to this document are not written")),
            "{:?}",
            t.last_error()
        );
        assert_eq!(requests(&mut t), 0);
        assert!(!path.exists());

        let seq = t.notes_seq();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert!(t.not_written().is_empty());
        assert_ne!(t.notes_seq(), seq, "the change reaches the notes");
        let s = summary_of(&path);
        assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
        assert!(t.close().is_ok());
        assert!(largest_record(tmp.path()) <= LIMIT);
    }

    /// After a compaction or takeover snapshot larger than a log record
    /// that holds edits in no file, the snapshot to rewrite the log with
    /// holds at least as much: at the real limit the session takes seconds
    /// to export it, on the thread that owns the stage. It is asked for
    /// again only after the longest delay (a minute), not 100 ms after the
    /// first request as for a failed write: the first answer is usually
    /// still on its way, and the answer to a request asked again before it
    /// came was another such export, thrown away (an app froze two or three
    /// times instead of once). Once the minute passed (the first answer was
    /// lost) and the request went out again, the next one waits a minute
    /// too. (An update larger than a record asks for no repair at all:
    /// `an_update_over_the_record_limit_makes_the_document_too_large_at_once`.)
    #[test]
    fn a_repair_after_a_record_too_large_is_not_asked_for_again_soon() {
        let b = blobs();
        let tmp = tempfile::tempdir().unwrap();
        let config = DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..limited()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        // To be asked for a snapshot to compact with.
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        assert_eq!(queued_requests(&mut t), 1, "compaction");
        // The compaction snapshot holds v2, which no file holds.
        t.send(filler(true, &b.v2, LIMIT)).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        assert_eq!(queued_requests(&mut t), 1, "asked for at once");
        // A failed write's repair with no answer is asked for again
        // 100 ms, 200 ms and 400 ms after the first request here.
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(requests(&mut t), 0);
        let b2 = &t.behind[&root()];
        assert!(b2.next_request > Instant::now() + Duration::from_secs(50));
        // And after that only every minute, not 100 ms, 200 ms, ...
        // after the request asked again once the first answer was lost.
        assert_eq!(b2.delay, BEHIND_MAX_DELAY);
        t.behind.get_mut(&root()).unwrap().next_request = Instant::now();
        assert_eq!(requests(&mut t), 1, "asked again");
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(requests(&mut t), 0);
        // The answer rewrites the log.
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert!(t.not_written().is_empty());
        assert!(t.close().is_ok());
    }

    /// An update larger than a log record, holding something our log does
    /// not, that comes first after we asked for a snapshot to compact with
    /// (or to take over another log): most likely the unsent edits our
    /// session sends right before its answer. No repair is asked for, as
    /// for any update over the limit, and the document is too large at
    /// once. The answer, right behind, still rewrites the log if it fits
    /// after all, or leaves the document too large (with its own size).
    /// If it does not come (the export failed), nothing is asked for
    /// either. A repair used to be asked for at once here: the session
    /// then exported a whole snapshot a second time, and rewrote the log
    /// twice, or threw the export away when it did not fit. Then the
    /// document was listed as being rewritten until the answer came, and a
    /// repair asked for after a minute, then every minute, if it did not.
    #[test]
    fn an_update_over_the_limit_before_a_snapshot_answer_asks_for_no_other() {
        let b = blobs();
        let config = DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..limited()
        };
        for answer in [Some(true), Some(false), None] {
            let tmp = tempfile::tempdir().unwrap();
            let mut t = transport(tmp.path(), "a", config.clone());
            drain(&mut t);
            t.send(updates(&b.v1, &b.snap1)).unwrap();
            t.send(updates(&b.v1, &b.snap1)).unwrap();
            assert_eq!(queued_requests(&mut t), 1, "compaction");
            let path = t.log_path(&root());
            let before = fs::read(&path).unwrap();
            let update = filler(false, &b.v2, LIMIT);
            let update_size = update.encoded_len() as u64;
            t.send(update).unwrap();
            assert_eq!(fs::read(&path).unwrap(), before, "not written");
            assert_eq!(
                t.not_written(),
                [(root(), NotWritten::TooLarge { size: update_size })]
            );
            assert_eq!(t.stats().oversized_updates, 1);
            assert_eq!(queued_requests(&mut t), 0, "no repair");
            match answer {
                Some(true) => {
                    t.send(snapshot(&b.v2, &b.snap2)).unwrap();
                    assert!(t.not_written().is_empty());
                    let s = summary_of(&path);
                    assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
                    assert_eq!(t.stats().compactions, 1);
                    assert!(t.close().is_ok());
                }
                Some(false) => {
                    let big = filler(true, &b.v2, LIMIT);
                    let size = big.encoded_len() as u64;
                    t.send(big).unwrap();
                    assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
                    assert!(t.close().unwrap_err().is_not_written());
                }
                None => {
                    assert_eq!(
                        t.not_written(),
                        [(root(), NotWritten::TooLarge { size: update_size })]
                    );
                    assert!(t.close().unwrap_err().is_not_written());
                }
            }
            assert!(t.behind.is_empty(), "{answer:?}");
            assert_eq!(requests(&mut t), 0, "{answer:?}");
        }
    }

    /// As above, for taking over a departed client's log of a document we
    /// have no log of (one only the departed client wrote to): the update
    /// over the limit that comes first after the takeover request asks for
    /// no repair either, and the document is too large at once; the answer
    /// still rewrites the log if it fits. A repair used to be asked for at
    /// once here (only our own log remembered the request), and the
    /// session exported the whole snapshot twice; then the document was
    /// listed as being rewritten until the answer came.
    #[test]
    fn an_update_over_the_limit_before_a_takeover_answer_asks_for_no_other() {
        let b = blobs();
        for fits in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let x = tmp.path().join(UPDATES).join("root").join("x.log");
            fs::create_dir_all(x.parent().unwrap()).unwrap();
            fs::write(
                &x,
                [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
            )
            .unwrap();
            two_hours_old(&x);
            let config = DirConfig {
                inactive_after: Some(Duration::from_secs(3600)),
                cleanup_interval: Duration::ZERO,
                cleanup_budget: Duration::MAX,
                ..limited()
            };
            let mut t = transport(tmp.path(), "a", config);
            t.poll();
            t.inbox.clear();
            t.poll();
            assert_eq!(queued_requests(&mut t), 1, "takeover");
            assert_eq!(t.stats().absorb_requests, 1);
            let path = t.log_path(&root());
            assert!(!path.exists(), "no log of ours");
            let update = filler(false, &b.v2, LIMIT);
            let update_size = update.encoded_len() as u64;
            t.send(update).unwrap();
            assert!(!path.exists(), "not written");
            assert_eq!(
                t.not_written(),
                [(root(), NotWritten::TooLarge { size: update_size })]
            );
            assert_eq!(queued_requests(&mut t), 0, "no repair");
            if fits {
                t.send(snapshot(&b.v2, &b.snap2)).unwrap();
                assert!(t.not_written().is_empty());
                let s = summary_of(&path);
                assert_eq!((s.records, s.base), (1, Some(b.v2.clone())));
                assert!(t.close().is_ok());
            } else {
                let big = filler(true, &b.v2, LIMIT);
                let size = big.encoded_len() as u64;
                t.send(big).unwrap();
                assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
                assert!(t.close().unwrap_err().is_not_written());
            }
            assert_eq!(queued_requests(&mut t), 0, "fits: {fits}");
            assert!(largest_record(tmp.path()) <= LIMIT);
        }
    }

    /// A cleanup pass does not ask to take over a departed client's log of
    /// a document whose own log is being rewritten (here deleted underneath
    /// us, also while a compaction request waits for its answer): the
    /// repair's snapshot, asked for already, holds everything our session
    /// has and takes the departed log over as well. The pass used
    /// to ask, and the session exported the whole snapshot a second time
    /// (one larger than a log record, likely). Once the repair rewrote our
    /// log, the next pass deletes the departed log.
    #[test]
    fn a_log_being_rewritten_asks_to_take_no_departed_log_over() {
        let b = blobs();
        let more = beyond(&b.v2);
        for awaited in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let x = tmp.path().join(UPDATES).join("root").join("x.log");
            fs::create_dir_all(x.parent().unwrap()).unwrap();
            fs::write(
                &x,
                [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
            )
            .unwrap();
            two_hours_old(&x);
            let config = DirConfig {
                compact_min_bytes: 1,
                compact_ratio: 1,
                inactive_after: Some(Duration::from_secs(3600)),
                cleanup_budget: Duration::MAX,
                ..limited()
            };
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            // Our log holds updates only: it holds no snapshot of the
            // departed log, so a pass would take that over.
            t.send(updates(&b.v2, &b.update)).unwrap();
            if awaited {
                t.send(updates(&b.v2, &b.update)).unwrap();
                assert_eq!(queued_requests(&mut t), 1, "compaction");
            }
            fs::remove_file(t.log_path(&root())).unwrap();
            t.send(updates(&more, &b.update)).unwrap();
            assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
            assert_eq!(queued_requests(&mut t), 1, "repair");
            t.config.cleanup_interval = Duration::ZERO;
            t.poll();
            assert_eq!(queued_requests(&mut t), 0, "awaited: {awaited}");
            assert_eq!(t.stats().absorb_requests, 0);
            assert!(x.exists());
            t.send(snapshot(&more, &b.snap2)).unwrap();
            assert!(t.not_written().is_empty());
            t.poll();
            assert!(!x.exists(), "taken over by the repair: {awaited}");
            assert_eq!(t.stats().absorb_requests, 0);
            assert_eq!(queued_requests(&mut t), 0);
            assert!(t.close().is_ok());
        }
    }

    /// A pass that skips a document whose log is being rewritten does not
    /// count it as asked: if the repair's snapshot does not take the
    /// departed log over (here it holds less than the departed log, as when
    /// our session cannot import all of it yet because its ops depend on
    /// ops the session lacks), a later pass asks, even though the folder
    /// has not changed since. Nor does the skip use the pass's takeover
    /// slot (next test).
    #[test]
    fn a_departed_log_skipped_during_a_rewrite_is_asked_for_later() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let x = tmp.path().join(UPDATES).join("root").join("x.log");
        fs::create_dir_all(x.parent().unwrap()).unwrap();
        fs::write(
            &x,
            [header("root"), record(updates(&b.v2, &b.update))].concat(),
        )
        .unwrap();
        two_hours_old(&x);
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_budget: Duration::MAX,
            ..limited()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        // Our log, deleted underneath us, is being rewritten.
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        fs::remove_file(t.log_path(&root())).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        assert_eq!(queued_requests(&mut t), 1, "repair");
        t.config.cleanup_interval = Duration::ZERO;
        t.poll();
        assert_eq!(t.stats().absorb_requests, 0, "skipped while behind");
        assert_eq!(queued_requests(&mut t), 0);
        // The repair holds less than x: our log does not take it over.
        t.send(snapshot(&b.v1, &b.snap1)).unwrap();
        assert!(t.not_written().is_empty());
        t.poll();
        assert!(x.exists());
        assert_eq!(t.stats().absorb_requests, 1, "asked by the next pass");
        assert_eq!(queued_requests(&mut t), 1);
    }

    /// A document skipped because its log is being rewritten does not use
    /// the pass's takeover slot (`absorb_per_pass`): the next document with
    /// a departed log is asked for in the same pass, not a pass later.
    #[test]
    fn a_log_being_rewritten_leaves_the_takeover_to_the_next_document() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let anim = DocKey::parse("anim/a").unwrap();
        for doc in [&anim, &root()] {
            let dir = tmp.path().join(UPDATES).join(doc.as_str());
            fs::create_dir_all(&dir).unwrap();
            let x = dir.join("x.log");
            let deltas = doc_record(doc, false, &b.v1, &b.snap1);
            fs::write(&x, [header(doc.as_str()), deltas].concat()).unwrap();
            two_hours_old(&x);
        }
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_budget: Duration::MAX,
            ..limited()
        };
        assert_eq!(config.absorb_per_pass, 1);
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        // `anim/a` comes first in a pass; its log, deleted underneath us, is
        // being rewritten.
        let small = |version: VersionVector| Message::Updates {
            doc: anim.clone(),
            version,
            data: vec![7; 16],
        };
        t.send(small(b.v1.clone())).unwrap();
        fs::remove_file(t.log_path(&anim)).unwrap();
        t.send(small(beyond(&b.v1))).unwrap();
        assert_eq!(t.not_written(), [(anim.clone(), NotWritten::Rewriting)]);
        assert_eq!(queued_requests(&mut t), 1, "repair");
        t.config.cleanup_interval = Duration::ZERO;
        t.poll();
        let asked: Vec<DocKey> = t
            .inbox
            .drain(..)
            .filter_map(|m| match m {
                Message::SnapshotRequest { doc } => Some(doc),
                _ => None,
            })
            .collect();
        assert_eq!(asked, [root()]);
        assert_eq!(t.stats().absorb_requests, 1);
    }

    /// A document whose snapshot to compact with was larger than a log
    /// record (not compacted), and whose log then falls behind for another
    /// reason (here it was deleted underneath us): the snapshot to rewrite
    /// the log with is no smaller, so the repair is asked for at once and
    /// again only after a minute, as after a message larger than a log
    /// record. It used to be asked again after 100 ms, 200 ms, ... (the
    /// poll interval): each answer before the first came was another whole
    /// snapshot over the limit, exported on the thread that owns the stage
    /// and thrown away.
    #[test]
    fn a_not_compacted_log_that_falls_behind_is_not_asked_for_again_soon() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let config = DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..limited()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        t.send(updates(&b.v2, &b.update)).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(queued_requests(&mut t), 1, "compaction");
        t.send(filler(true, &b.v2, LIMIT)).unwrap();
        assert_eq!(t.not_compacted(), [root()]);
        fs::remove_file(t.log_path(&root())).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.stats().repairs, 1);
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        assert_eq!(queued_requests(&mut t), 1, "asked for at once");
        // A failed write's repair with no answer is asked for again 100 ms,
        // 200 ms and 400 ms after the first request here.
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(requests(&mut t), 0);
        let behind = &t.behind[&root()];
        assert!(behind.next_request > Instant::now() + Duration::from_secs(50));
        assert_eq!(behind.delay, BEHIND_MAX_DELAY);
        // The answer does not fit either.
        let big = filler(true, &b.v2, LIMIT);
        let size = big.encoded_len() as u64;
        t.send(big).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
        assert_eq!(requests(&mut t), 0);
        assert!(t.close().unwrap_err().is_not_written());
    }

    /// A snapshot to compact our log with that is larger than a log record:
    /// our log is intact, so nothing is missing. It stays as it is byte for
    /// byte, edits are appended as usual, no snapshot is asked for again
    /// (not even once the log more than doubled), the document is listed as
    /// not compacted (not as unwritten), and closing succeeds. A snapshot
    /// that fits still compacts it.
    #[test]
    fn a_compaction_snapshot_over_the_record_limit_is_not_written() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let config = DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..limited()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        let path = t.log_path(&root());
        t.send(updates(&b.v2, &b.update)).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(requests(&mut t), 1);
        let before = fs::read(&path).unwrap();
        let seq = t.notes_seq();
        t.send(filler(true, &b.v2, LIMIT)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), before, "left as it is");
        assert_eq!(t.not_compacted(), [root()]);
        assert!(t.not_written().is_empty());
        assert_ne!(t.notes_seq(), seq);
        assert!(
            t.last_error().is_some_and(|e| e.contains("not compacted")),
            "{:?}",
            t.last_error()
        );
        assert_eq!(t.stats().compactions, 0);
        loop {
            let written = t.stats().records_written;
            t.send(updates(&b.v2, &b.update)).unwrap();
            assert_eq!(t.stats().records_written, written + 1);
            assert_eq!(requests(&mut t), 0);
            if fs::metadata(&path).unwrap().len() > 3 * before.len() as u64 {
                break;
            }
        }
        assert!(t.close().is_ok());
        assert!(largest_record(tmp.path()) <= LIMIT);

        let seq = t.notes_seq();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(t.stats().compactions, 1);
        assert!(t.not_compacted().is_empty());
        assert_ne!(t.notes_seq(), seq, "the change reaches the notes");
        assert_eq!(summary_of(&path).records, 1);
    }

    /// Taking over a departed client's log asks for a snapshot; one larger
    /// than a log record (holding only what the folder holds: a session
    /// sends its unsent edits first) is not written, and the document is
    /// not asked for again, also after the folder changed (which would ask
    /// again otherwise). The departed log stays.
    #[test]
    fn a_departed_log_is_not_taken_over_with_a_snapshot_over_the_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let dir = tmp.path().join(UPDATES).join("root");
        fs::create_dir_all(&dir).unwrap();
        let x = dir.join("x.log");
        fs::write(
            &x,
            [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
        )
        .unwrap();
        two_hours_old(&x);
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            cleanup_budget: Duration::MAX,
            ..limited()
        };
        let mut a = transport(tmp.path(), "a", config);
        a.poll();
        a.inbox.clear();
        let asked = |a: &mut DirTransport| -> usize {
            a.poll();
            a.inbox
                .drain(..)
                .filter(|m| matches!(m, Message::SnapshotRequest { .. }))
                .count()
        };
        assert_eq!(asked(&mut a), 1);
        assert_eq!(a.stats().absorb_requests, 1);
        a.send(filler(true, &b.v1, LIMIT)).unwrap();
        assert_eq!(a.not_compacted(), [root()]);
        assert!(a.not_written().is_empty());
        // The folder changes (our own edits): still not asked again.
        a.send(updates(&b.v2, &b.update)).unwrap();
        for _ in 0..3 {
            assert_eq!(asked(&mut a), 0);
        }
        assert_eq!(a.stats().absorb_requests, 1);
        assert!(x.exists());
        assert!(a.close().is_ok());
        assert!(largest_record(tmp.path()) <= LIMIT);
    }

    /// A snapshot to compact or to take over with that is larger than a
    /// log record and holds edits the folder does not hold (sent with it
    /// only: a session that answered before sending them, which
    /// `SyncSession` no longer does). The session counts them as written,
    /// so the log is rewritten from a snapshot as after a failed write
    /// (listed as `Rewriting`, a snapshot asked for at once, nothing more
    /// appended), and the repair's snapshot, too large as well, leaves the
    /// document `TooLarge` and closing failing. Not listed as not
    /// compacted: the log is not intact. Nothing is written that claims
    /// the edits.
    #[test]
    fn a_snapshot_over_the_limit_with_edits_in_no_file_rewrites_the_log() {
        let b = blobs();
        for takeover in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let config = DirConfig {
                compact_min_bytes: 1,
                compact_ratio: 1,
                ..limited()
            };
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            let path = t.log_path(&root());
            if takeover {
                // A departed client's log holds v1; we hold nothing yet.
                let dir = tmp.path().join(UPDATES).join("root");
                fs::create_dir_all(&dir).unwrap();
                fs::write(
                    dir.join("x.log"),
                    [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
                )
                .unwrap();
                drain(&mut t);
                assert!(!path.exists());
            } else {
                t.send(updates(&b.v1, &b.snap1)).unwrap();
                t.send(updates(&b.v1, &b.snap1)).unwrap();
                assert_eq!(requests(&mut t), 1);
            }
            let seq = t.notes_seq();
            t.send(filler(true, &b.v2, LIMIT)).unwrap();
            assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
            assert!(t.not_compacted().is_empty());
            assert_ne!(t.notes_seq(), seq);
            assert!(
                t.last_error().is_some_and(|e| e.contains("in no file")),
                "{:?}",
                t.last_error()
            );
            assert_eq!(queued_requests(&mut t), 1, "a repair is asked for at once");
            let written = t.stats().records_written;
            t.send(updates(&b.v2, &b.update)).unwrap();
            assert_eq!(t.stats().records_written, written, "nothing appended");
            let big = filler(true, &b.v2, LIMIT);
            let size = big.encoded_len() as u64;
            t.send(big).unwrap();
            assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
            assert!(t.close().is_err());
            if takeover {
                assert!(!path.exists());
            } else {
                let summary = summary_of(&path);
                assert_eq!((summary.records, summary.vmax), (2, b.v1.clone()));
            }
            assert!(largest_record(tmp.path()) <= LIMIT);
        }
    }

    /// A newer build replaced our log while we ran (locks that do not
    /// work), and the snapshot to rewrite the log with is larger than a log
    /// record: the document is listed as newer (what a snapshot that fits
    /// finds, see `a_newer_log_that_appears_underneath_us_is_not_replaced`),
    /// not as too large, also when its log was not compacted before. The
    /// newer log is left as it is, and closing fails: the edits sent since
    /// the log fell behind are in no file.
    #[test]
    fn a_repair_snapshot_over_the_limit_still_finds_a_newer_log() {
        let newer = NotWritten::NewerFormat {
            version: u64::from(LOG_VERSION) + 1,
        };
        for not_compacted in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let b = blobs();
            let config = DirConfig {
                compact_min_bytes: 1,
                compact_ratio: 1,
                ..limited()
            };
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            let path = t.log_path(&root());
            t.send(updates(&b.v2, &b.update)).unwrap();
            t.send(updates(&b.v2, &b.update)).unwrap();
            if not_compacted {
                t.send(filler(true, &b.v2, LIMIT)).unwrap();
                assert_eq!(t.not_compacted(), [root()]);
            }
            let bytes = [newer_header("root"), b"\x01future".to_vec()].concat();
            replace(&path, &bytes);
            t.send(updates(&b.v2, &b.update)).unwrap();
            assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
            t.send(filler(true, &b.v2, LIMIT)).unwrap();
            assert_eq!(t.not_written(), [(root(), newer)], "{not_compacted}");
            assert!(t.not_compacted().is_empty());
            assert!(
                t.last_error().is_some_and(|e| e.contains("newer version")),
                "{:?}",
                t.last_error()
            );
            for _ in 0..3 {
                drain(&mut t);
                t.send(updates(&b.v2, &b.update)).unwrap();
                t.send(filler(true, &b.v2, LIMIT)).unwrap();
            }
            assert_eq!(t.not_written(), [(root(), newer)]);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            let e = t.close().unwrap_err();
            assert!(e.to_string().contains("newer version"), "{e}");
        }
    }

    /// Gets `root` of `t` into `too_large`: our log is deleted, so the next
    /// update falls behind, and the snapshot to rewrite the log with is
    /// larger than a log record. The path of our log.
    fn make_too_large(t: &mut DirTransport, b: &Blobs) -> PathBuf {
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let path = t.log_path(&root());
        fs::remove_file(&path).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        t.inbox.clear();
        let big = filler(true, &b.v2, LIMIT);
        let size = big.encoded_len() as u64;
        t.send(big).unwrap();
        assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
        path
    }

    /// A newer build running as this client (where locks do not work)
    /// writes our log of a document whose log lacked edits: the document is
    /// listed once, as newer, and closing still fails, because the edits the
    /// session sent since the log fell behind are in no file. It used to
    /// succeed once the newer log was found.
    #[test]
    fn edits_missing_from_a_log_found_newer_still_fail_the_close() {
        let newer = NotWritten::NewerFormat {
            version: u64::from(LOG_VERSION) + 1,
        };
        for too_large in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let b = blobs();
            let mut t = transport(tmp.path(), "a", limited());
            drain(&mut t);
            // No log of ours yet, and the first update is not written (our
            // log's place holds a directory): the log lacks its edits.
            let path = t.log_path(&root());
            fs::create_dir_all(&path).unwrap();
            assert!(t.send(updates(&b.v1, &b.snap1)).is_err());
            assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
            fs::remove_dir(&path).unwrap();
            if too_large {
                t.send(filler(true, &b.v1, LIMIT)).unwrap();
                assert!(matches!(
                    t.not_written()[..],
                    [(_, NotWritten::TooLarge { .. })]
                ));
            }
            assert!(t.close().is_err());
            fs::write(
                &path,
                [newer_header("root"), b"\x01future".to_vec()].concat(),
            )
            .unwrap();
            drain(&mut t);
            assert_eq!(t.not_written(), [(root(), newer)], "{too_large}");
            let e = t.close().unwrap_err();
            assert!(e.to_string().contains("newer version"), "{too_large}: {e}");
        }
    }

    /// A document whose log is `too_large` is not taken over either: a
    /// departed client's log of it would otherwise ask for its (too large)
    /// snapshot again every time the folder changed.
    #[test]
    fn a_departed_log_of_a_too_large_document_is_not_taken_over() {
        use bae_model::loro::ExportMode;
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let dir = tmp.path().join(UPDATES).join("root");
        fs::create_dir_all(&dir).unwrap();
        let x = dir.join("x.log");
        fs::write(
            &x,
            [header("root"), record(updates(&b.v1, &b.snap1))].concat(),
        )
        .unwrap();
        two_hours_old(&x);
        let config = DirConfig {
            inactive_after: Some(Duration::from_secs(3600)),
            cleanup_interval: Duration::ZERO,
            cleanup_budget: Duration::MAX,
            ..limited()
        };
        let mut a = transport(tmp.path(), "a", config);
        let asked = |a: &mut DirTransport| -> usize {
            a.poll();
            a.inbox
                .drain(..)
                .filter(|m| matches!(m, Message::SnapshotRequest { .. }))
                .count()
        };
        while a.stats().absorb_requests == 0 {
            asked(&mut a);
            assert!(a.stats().polls < 5);
        }
        make_too_large(&mut a, &b);
        for i in 0..3u64 {
            // Another client edits: the folder changes (ours would not:
            // nothing more is written for a document too large).
            let other = LoroDoc::new();
            other.set_peer_id(100 + i).unwrap();
            other.get_map("m").insert("z", format!("{i}")).unwrap();
            other.commit();
            let name = format!("z{i}");
            let header = LogHeader {
                format: LOG_FORMAT.to_owned(),
                version: LOG_VERSION,
                doc: "root".to_owned(),
                client: name.clone(),
                generation: new_generation(),
            };
            let header = encode_record(&serde_json::to_vec(&header).unwrap(), MAX_HEADER).unwrap();
            let data = other.export(ExportMode::all_updates()).unwrap();
            fs::write(
                dir.join(format!("{name}.log")),
                [header, record(updates(&other.oplog_vv(), &data))].concat(),
            )
            .unwrap();
            assert_eq!(asked(&mut a), 0, "{i}");
        }
        assert_eq!(a.stats().absorb_requests, 1);
        assert!(x.exists());
    }

    /// A document is listed for one reason at a time: found newer after it
    /// was too large or not compacted, it is listed only as newer; a
    /// snapshot that fits after all whose write fails makes a too-large one
    /// `Rewriting` only; a not compacted one whose log then falls behind
    /// (deleted underneath us) is also `Rewriting` until the repair (asked
    /// for at once: the answer to the compaction request came, so none is
    /// awaited), and only `TooLarge` once the repair's snapshot does not
    /// fit either; a not compacted one that gets an update over the limit
    /// is only `TooLarge`, at once (no repair is asked for: its snapshot
    /// holds that update, so it does not fit either; it used to be
    /// `Rewriting` first, with a repair asked for at once).
    #[test]
    fn a_document_is_listed_for_one_reason_at_a_time() {
        let newer = NotWritten::NewerFormat {
            version: u64::from(LOG_VERSION) + 1,
        };
        let b = blobs();
        // Too large, then our log is found newer by a snapshot that fits.
        let tmp = tempfile::tempdir().unwrap();
        let mut t = transport(tmp.path(), "a", limited());
        drain(&mut t);
        let path = make_too_large(&mut t, &b);
        fs::write(
            &path,
            [newer_header("root"), b"\x01future".to_vec()].concat(),
        )
        .unwrap();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(t.not_written(), [(root(), newer)]);
        assert!(t.not_compacted().is_empty());

        // Not compacted, then the same.
        let tmp = tempfile::tempdir().unwrap();
        let config = DirConfig {
            compact_min_bytes: 1,
            compact_ratio: 1,
            ..limited()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        let path = t.log_path(&root());
        t.send(updates(&b.v2, &b.update)).unwrap();
        t.send(updates(&b.v2, &b.update)).unwrap();
        t.inbox.clear();
        t.send(filler(true, &b.v2, LIMIT)).unwrap();
        assert_eq!(t.not_compacted(), [root()]);
        fs::write(
            &path,
            [newer_header("root"), b"\x01future".to_vec()].concat(),
        )
        .unwrap();
        t.send(snapshot(&b.v2, &b.snap2)).unwrap();
        assert_eq!(t.not_written(), [(root(), newer)]);
        assert!(t.not_compacted().is_empty());
        // The snapshot is not written, although the log lacked nothing
        // before (`write_fresh` itself makes closing fail for it).
        assert!(t.close().unwrap_err().is_not_written());

        // Too large, then a snapshot that fits fails to be written: our log's
        // place holds a directory.
        let tmp = tempfile::tempdir().unwrap();
        let mut t = transport(tmp.path(), "a", limited());
        drain(&mut t);
        let path = make_too_large(&mut t, &b);
        fs::create_dir(&path).unwrap();
        let e = t.send(snapshot(&b.v2, &b.snap2)).unwrap_err();
        assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
        // The failed write is an I/O error; the close's error for what it
        // left not written is not (an admin is told about a disk only for
        // the first).
        assert!(!e.is_not_written(), "{e:?}");
        assert!(t.close().unwrap_err().is_not_written());

        // Not compacted, then the log falls behind and the repair's snapshot
        // does not fit either.
        for deleted in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let config = DirConfig {
                compact_min_bytes: 1,
                compact_ratio: 1,
                ..limited()
            };
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            let path = t.log_path(&root());
            t.send(updates(&b.v2, &b.update)).unwrap();
            t.send(updates(&b.v2, &b.update)).unwrap();
            t.inbox.clear();
            t.send(filler(true, &b.v2, LIMIT)).unwrap();
            assert_eq!(t.not_compacted(), [root()]);
            if deleted {
                fs::remove_file(&path).unwrap();
                t.send(updates(&b.v2, &b.update)).unwrap();
            } else {
                let update = filler(false, &beyond(&b.v2), LIMIT);
                let size = update.encoded_len() as u64;
                t.send(update).unwrap();
                assert_eq!(queued_requests(&mut t), 0, "no repair");
                assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
                assert!(t.not_compacted().is_empty());
                continue;
            }
            // Asked for at once: the compaction's answer (too large) came,
            // so nothing is awaited any more.
            assert_eq!(queued_requests(&mut t), 1, "asked for at once: {deleted}");
            assert_eq!(t.not_written(), [(root(), NotWritten::Rewriting)]);
            assert_eq!(t.not_compacted(), [root()], "{deleted}");
            let big = filler(true, &b.v2, LIMIT);
            let size = big.encoded_len() as u64;
            t.send(big).unwrap();
            assert_eq!(t.not_written(), [(root(), NotWritten::TooLarge { size })]);
            assert!(t.not_compacted().is_empty(), "{deleted}");
        }
    }

    /// `encode_record` refuses a payload over its limit (at most 1 GiB, what
    /// readers take) instead of panicking (at 4 GiB) or writing a record no
    /// reader reads (over 1 GiB), and before copying anything. A presence
    /// over the limit is not written either: `last_error` says so and the
    /// link goes on (an error would end a `ThreadedTransport`'s link).
    #[test]
    fn encode_record_refuses_instead_of_panicking() {
        // One byte over the real limit. Zeroed by the allocator (`calloc`)
        // and never touched, so it costs no memory.
        let big = vec![0u8; MAX_RECORD + 1];
        for limit in [MAX_RECORD, usize::MAX] {
            // Only the error is compared (and printed): a record wrongly made
            // would be over 1 GiB.
            assert_eq!(
                encode_record(&big, limit).err(),
                Some(RecordTooLarge {
                    size: MAX_RECORD + 1,
                    limit: MAX_RECORD
                })
            );
        }
        drop(big);
        assert!(encode_record(&[1; 11], 10).is_err());
        let record = encode_record(&[1; 10], 10).unwrap();
        assert_eq!(parse_records(&record), (vec![&[1u8; 10][..]], record.len()));

        let tmp = tempfile::tempdir().unwrap();
        let config = DirConfig {
            record_limit: 1024,
            ..quick()
        };
        let mut t = transport(tmp.path(), "a", config);
        drain(&mut t);
        let presence = |len: usize| Message::Presence {
            client: ClientId::new("a").unwrap(),
            seq: 1,
            ttl_ms: 10_000,
            state: Some(vec![1; len]),
        };
        let file = tmp.path().join(PRESENCE).join("a.presence");
        let seq = t.notes_seq();
        t.send(presence(2048)).unwrap();
        assert!(!file.exists());
        assert!(
            t.last_error()
                .is_some_and(|e| e.contains("presence is not written")),
            "{:?}",
            t.last_error()
        );
        assert_ne!(t.notes_seq(), seq);
        assert_eq!(largest_record(tmp.path()), 0);
        t.send(presence(100)).unwrap();
        assert!(file.exists());
        assert!(t.close().is_ok());
    }

    /// A snapshot no larger than the limit is written as before: one
    /// `Snapshot` record after a header of exactly the same bytes as
    /// before (no new fields). One byte more and it is not written (the
    /// log holds what it holds: the session sent it as updates first).
    #[test]
    fn a_snapshot_at_the_record_limit_is_one_record_as_before() {
        let b = blobs();
        let snap = snapshot(&b.v2, &b.snap2);
        let limit = snap.encoded_len();
        assert!(updates(&b.v1, &b.snap1).encoded_len() < limit - 1);
        assert!(updates(&b.v2, &b.update).encoded_len() < limit - 1);
        for (record_limit, written) in [(limit, true), (limit - 1, false)] {
            let tmp = tempfile::tempdir().unwrap();
            let config = DirConfig {
                record_limit,
                ..quick()
            };
            let mut t = transport(tmp.path(), "a", config);
            drain(&mut t);
            t.send(updates(&b.v1, &b.snap1)).unwrap();
            t.send(updates(&b.v2, &b.update)).unwrap();
            t.send(snap.clone()).unwrap();
            let bytes = fs::read(t.log_path(&root())).unwrap();
            let (records, used) = parse_records(&bytes);
            assert_eq!(used, bytes.len());
            let header = parse_header(records[0]).unwrap();
            assert_eq!(
                std::str::from_utf8(records[0]).unwrap(),
                format!(
                    r#"{{"format":"bae.sync.log","version":1,"doc":"root","client":"a","generation":"{}"}}"#,
                    header.generation
                )
            );
            if written {
                assert_eq!(records.len(), 2);
                assert_eq!(Message::decode(records[1]).unwrap(), snap);
                assert_eq!(t.stats().compactions, 1);
                assert!(t.not_compacted().is_empty());
            } else {
                assert_eq!(records.len(), 3);
                for r in &records[1..] {
                    assert!(matches!(
                        Message::decode(r).unwrap(),
                        Message::Updates { .. }
                    ));
                }
                assert_eq!(t.stats().compactions, 0);
                assert_eq!(t.not_compacted(), [root()]);
            }
            assert!(t.not_written().is_empty());
        }
    }

    // ---- a folder that goes away ----

    /// A poll interval no test reaches: only `poll_soon` (or the first
    /// `recv`) polls, so writes happen between two polls, before the next
    /// one could notice that the folder is gone.
    #[cfg(unix)]
    fn no_polls() -> DirConfig {
        DirConfig {
            poll_interval: Duration::from_secs(3600),
            watch: false,
            ..DirConfig::default()
        }
    }

    #[cfg(unix)]
    fn presence_of(client: &str) -> Message {
        Message::Presence {
            client: ClientId::new(client).unwrap(),
            seq: 1,
            ttl_ms: 15_000,
            state: Some(b"here".to_vec()),
        }
    }

    fn not_found(r: Result<(), SyncError>) -> bool {
        matches!(r, Err(SyncError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound)
    }

    /// A transport of "a" on `<tmp>/Film.bae` that wrote to its log of
    /// `root`, after the project directory was moved away to
    /// `<tmp>/Away.bae` (a NAS share unmounted) before the next poll.
    /// Unix: Windows does not let a folder with an open lock file be moved.
    #[cfg(unix)]
    fn gone_after_a_write(tmp: &Path) -> (DirTransport, PathBuf, PathBuf) {
        let dir = tmp.join("Film.bae");
        fs::create_dir(&dir).unwrap();
        let b = blobs();
        let mut t = transport(&dir, "a", no_polls());
        drain(&mut t);
        t.send(updates(&b.v1, &b.snap1)).unwrap();
        let away = tmp.join("Away.bae");
        fs::rename(&dir, &away).unwrap();
        (t, dir, away)
    }

    /// An edit to a document whose log the folder lost with the folder:
    /// the send fails at once, instead of asking our session for a
    /// snapshot whose rewrite would recreate the folder on the local disk,
    /// and nothing is created where the folder was. The edit stays unwritten
    /// (`close` says so), and the folder can be moved back (spec 4.3, 4.4).
    #[cfg(unix)]
    #[test]
    fn an_edit_after_the_folder_went_away_fails_and_creates_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut t, dir, away) = gone_after_a_write(tmp.path());
        let b = blobs();
        assert!(not_found(t.send(updates(&b.v2, &b.update))));
        assert_eq!(t.stats().repairs, 0);
        assert!(!dir.exists());
        assert!(t.close().is_err());
        fs::rename(&away, &dir).unwrap();
    }

    /// The first write to a document this session, with the folder gone:
    /// starting its log does not create the folder again either.
    #[cfg(unix)]
    #[test]
    fn a_first_log_after_the_folder_went_away_creates_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut t, dir, away) = gone_after_a_write(tmp.path());
        let b = blobs();
        let anim = DocKey::parse("anim/a").unwrap();
        let sent = t.send(Message::Updates {
            doc: anim.clone(),
            version: b.v1.clone(),
            data: b.snap1.clone(),
        });
        assert!(not_found(sent));
        assert!(!dir.exists());
        assert!(t.close().is_err());
        fs::rename(&away, &dir).unwrap();
    }

    /// A snapshot (compaction, or the answer to a repair request) with the
    /// folder gone: not written to a folder recreated on the local disk; the
    /// log stays behind and `close` reports it.
    #[cfg(unix)]
    #[test]
    fn a_snapshot_after_the_folder_went_away_creates_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut t, dir, away) = gone_after_a_write(tmp.path());
        let b = blobs();
        assert!(not_found(t.send(snapshot(&b.v2, &b.snap2))));
        assert!(!dir.exists());
        assert!(t.behind.contains_key(&root()));
        assert!(t.close().is_err());
        fs::rename(&away, &dir).unwrap();
    }

    /// A presence heartbeat with the folder gone fails instead of creating
    /// the project directory with `presence/` in it; with an empty directory
    /// in its place (the mount point of an unmounted share) it fails too and
    /// writes nothing into it, so the folder can be moved back (spec 4.3).
    #[cfg(unix)]
    #[test]
    fn presence_after_the_folder_went_away_creates_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut t, dir, away) = gone_after_a_write(tmp.path());
        assert!(not_found(t.send(presence_of("a"))));
        assert!(!dir.exists());

        fs::create_dir(&dir).unwrap();
        assert!(not_found(t.send(presence_of("a"))));
        assert!(fs::read_dir(&dir).unwrap().next().is_none());
        fs::remove_dir(&dir).unwrap();
        fs::rename(&away, &dir).unwrap();
    }

    /// The folder deleted, and made again by somebody else before we looked:
    /// everything a link looks for by name is there but our own files. The
    /// next look at who is here fails the link, as does a heartbeat, which is
    /// not left in the new folder; so does a copy of the folder put in its
    /// place, with a lock file that is not the one we hold. A new link on it
    /// is fine.
    #[cfg(unix)]
    #[test]
    fn a_folder_made_again_is_not_the_one_we_had() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Film.bae");
        fs::create_dir(&dir).unwrap();
        // Scans only every 4 intervals, once everyone's edits come live; the
        // heartbeats are looked at every interval.
        let config = || DirConfig {
            poll_interval: Duration::from_millis(100),
            ..no_polls()
        };
        for copied in [false, true] {
            let mut t = transport(&dir, "a", config());
            let _front = t.start_live(Arc::new(|| {})).unwrap();
            drain(&mut t);
            t.send(presence_of("a")).unwrap();
            fs::rename(&dir, tmp.path().join("Away.bae")).unwrap();
            fs::create_dir_all(dir.join(UPDATES)).unwrap();
            fs::create_dir(dir.join(PRESENCE)).unwrap();
            if copied {
                fs::write(dir.join(UPDATES).join("a.lock"), b"").unwrap();
            }
            assert!(not_found(t.send(presence_of("a"))));
            assert!(!dir.join(PRESENCE).join("a.presence").exists());

            // Not due for a scan, only for a look.
            t.last_poll = Some(Instant::now());
            t.last_look = None;
            t.here = BTreeMap::from([(PathBuf::from("b"), true)]);
            t.poll_now = false;
            let polls = t.stats().polls;
            assert!(not_found(t.recv().map(|_| ())));
            assert_eq!(t.stats().polls, polls);
            drop(t);

            let mut again = transport(&dir, "a", config());
            drain(&mut again);
            again.send(presence_of("a")).unwrap();
            drop(again);
            fs::remove_dir_all(tmp.path().join("Away.bae")).unwrap();
        }
    }

    /// An empty directory where the folder was (the mount point of an
    /// unmounted share): a rejoin (`DirConfig::rejoin`, a reconnect) fails,
    /// writable or read-only, and creates nothing in it; the first join
    /// still creates `updates/` and `presence/` (spec 7.4).
    #[test]
    fn a_rejoin_does_not_take_an_empty_directory_for_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let id = ClientId::new("a").unwrap();
        let rejoin = DirConfig {
            rejoin: true,
            ..quick()
        };
        let empty = |dir: &Path| fs::read_dir(dir).unwrap().next().is_none();
        let opened = DirTransport::open(tmp.path(), id.clone(), rejoin.clone());
        assert!(not_found(opened.map(drop)));
        assert!(empty(tmp.path()));
        let opened = DirTransport::open_read_only(tmp.path(), id.clone(), rejoin.clone());
        assert!(not_found(opened.map(drop)));
        assert!(empty(tmp.path()));

        // Joined read-only before anyone wrote to it: fine, nothing created.
        let t = DirTransport::open_read_only(tmp.path(), id.clone(), quick()).unwrap();
        assert!(!t.has_updates());
        drop(t);
        assert!(empty(tmp.path()));

        let t = DirTransport::open(tmp.path(), id.clone(), quick()).unwrap();
        assert!(t.has_updates());
        drop(t);
        assert!(tmp.path().join(UPDATES).is_dir());
        assert!(tmp.path().join(PRESENCE).is_dir());
        DirTransport::open(tmp.path(), id.clone(), rejoin.clone()).unwrap();
        DirTransport::open_read_only(tmp.path(), id, rejoin).unwrap();
    }

    /// [`DirConfig::first`]: `updates/` is made where the project is, in no
    /// other folder, and not where this user may not write.
    #[test]
    fn the_first_link_shares_a_project_folder_only() {
        let tmp = tempfile::tempdir().unwrap();
        let open = || {
            let first = DirConfig {
                rejoin: true,
                first: true,
                ..quick()
            };
            DirTransport::open(tmp.path(), ClientId::new("a").unwrap(), first).map(drop)
        };
        assert!(not_found(open()));
        assert!(fs::read_dir(tmp.path()).unwrap().next().is_none());

        fs::write(tmp.path().join(MANIFEST), "{}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let may = |mode| fs::set_permissions(tmp.path(), fs::Permissions::from_mode(mode));
            may(0o555).unwrap();
            assert!(matches!(open(), Err(SyncError::NotShared { .. })));
            assert!(!tmp.path().join(UPDATES).exists());
            may(0o755).unwrap();
        }
        open().unwrap();
        assert!(tmp.path().join(UPDATES).is_dir());
        open().unwrap();
    }

    /// A folder opened read-only with `updates/` in it: once `updates/` is
    /// gone (an empty directory in the folder's place), the next poll fails
    /// the link like a writable one's, not just when the project directory
    /// itself is gone (spec 4.4).
    #[test]
    fn a_read_only_link_needs_the_updates_it_found() {
        let tmp = tempfile::tempdir().unwrap();
        drop(transport(tmp.path(), "w", quick()));
        let mut t =
            DirTransport::open_read_only(tmp.path(), ClientId::new("a").unwrap(), quick()).unwrap();
        assert!(t.has_updates());
        drain(&mut t);
        fs::remove_dir_all(tmp.path().join(UPDATES)).unwrap();
        assert!(not_found(t.recv().map(drop)));
    }

    /// Once the session said which documents it still holds
    /// (`set_held_docs`, before closing), closing fails only for unwritten
    /// edits of those: a deleted branch's or a removed sublayer's are given
    /// up, whatever kept them from being written (a log being rewritten, a
    /// repair snapshot larger than a record, a log of a newer format).
    /// Nothing we know of its log is dropped: held again, closing fails for
    /// it again (the same key can come back, e.g. an undo puts a sublayer
    /// back), and once the log is rewritten closing succeeds. Before the
    /// documents were given every document counted. Closing used to fail
    /// for a deleted branch's log at every quit for the rest of the link.
    #[test]
    fn closing_fails_only_for_documents_the_session_holds() {
        let other = DocKey::parse("anim/a").unwrap();
        let held = |docs: &[&DocKey]| docs.iter().map(|&d| d.clone()).collect::<BTreeSet<_>>();
        for reason in ["rewriting", "too large", "newer format"] {
            let tmp = tempfile::tempdir().unwrap();
            let b = blobs();
            let mut t = match reason {
                "rewriting" => {
                    let mut t = transport(tmp.path(), "a", quick());
                    drain(&mut t);
                    t.send(updates(&b.v1, &b.snap1)).unwrap();
                    fs::remove_file(t.log_path(&root())).unwrap();
                    t.send(updates(&b.v2, &b.update)).unwrap();
                    t
                }
                "too large" => {
                    let mut t = transport(tmp.path(), "a", limited());
                    drain(&mut t);
                    make_too_large(&mut t, &b);
                    t
                }
                _ => {
                    let dir = tmp.path().join(UPDATES).join("root");
                    fs::create_dir_all(&dir).unwrap();
                    let bytes = [newer_header("root"), b"\x01future".to_vec()].concat();
                    fs::write(dir.join("a.log"), bytes).unwrap();
                    let mut t = transport(tmp.path(), "a", quick());
                    drain(&mut t);
                    t.send(updates(&b.v1, &b.snap1)).unwrap();
                    t
                }
            };
            let listed = t.not_written();
            assert_eq!(listed.len(), 1, "{reason}: {listed:?}");
            assert!(t.close().unwrap_err().is_not_written(), "{reason}");

            // No longer held: its unwritten edits are given up.
            t.set_held_docs(&held(&[&other]));
            assert!(t.close().is_ok(), "{reason}");
            assert_eq!(t.not_written(), listed, "{reason}: kept");

            // Held again.
            t.set_held_docs(&held(&[&root(), &other]));
            let e = t.close().unwrap_err();
            assert!(e.is_not_written(), "{reason}: {e:?}");
            let path = t.log_path(&root()).display().to_string();
            assert!(e.to_string().contains(&path), "{reason}: {e}");
            if reason == "rewriting" {
                t.send(snapshot(&b.v2, &b.snap2)).unwrap();
                assert!(t.not_written().is_empty());
                assert!(t.close().is_ok());
            }
        }
    }

    /// Where another's log grew but reads as zeros (#1242: macOS's SMB
    /// client served cached pages, zeros where the data had arrived since;
    /// a writer's length can also show before its data), nothing is taken
    /// for data and the log is not judged damaged: the next poll reads from
    /// there again, also when the file's length and time are the same by
    /// then, and gets the record. Such logs are read uncached on macOS.
    #[test]
    fn a_tail_read_as_zeros_is_read_again_once_the_data_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut alice = transport(tmp.path(), "alice", quick());
        let mut bob = transport(tmp.path(), "bob", quick());
        drain(&mut alice);
        drain(&mut bob);
        bob.send(updates(&b.v1, &b.snap1)).unwrap();
        let versions = |msgs: Vec<Message>| -> Vec<VersionVector> {
            msgs.into_iter()
                .filter_map(|m| match m {
                    Message::Updates { version, .. } => Some(version),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(versions(drain(&mut alice)), std::slice::from_ref(&b.v1));

        let log = bob.log_path(&root());
        let record = encode_record(&updates(&b.v2, &b.update).encode(), MAX_RECORD).unwrap();
        let at = fs::metadata(&log).unwrap().len();
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let file = OpenOptions::new().write(true).open(&log).unwrap();
        file.set_len(at + record.len() as u64).unwrap();
        file.set_modified(when).unwrap();
        assert!(
            versions(drain(&mut alice)).is_empty(),
            "zeros are no record"
        );
        let mut file = OpenOptions::new().write(true).open(&log).unwrap();
        file.seek(SeekFrom::Start(at)).unwrap();
        file.write_all(&record).unwrap();
        file.set_modified(when).unwrap();
        drop(file);
        assert_eq!(versions(drain(&mut alice)), std::slice::from_ref(&b.v2));
        assert!(alice.last_error.is_none(), "{:?}", alice.last_error);

        let f = open_log_to_read(&log).unwrap();
        #[cfg(target_os = "macos")]
        bae_model::durable::no_cache(&f).unwrap();
        drop(f);
    }

    /// A log someone starts is read from the path their presence names,
    /// before a listing of its folder shows it (#1222: macOS's SMB client
    /// listed `updates/<layer>/` from its cache for about ten seconds after
    /// a collaborator first wrote that layer, appending to a log it listed
    /// already showed at once). Without a presence naming it (a build from
    /// before, or none written yet), the log shows once a listing does.
    #[test]
    fn a_new_log_is_read_from_the_path_its_owners_presence_names() {
        let tmp = tempfile::tempdir().unwrap();
        let b = blobs();
        let mut alice = transport(tmp.path(), "alice", quick());
        let mut bob = transport(tmp.path(), "bob", quick());
        drain(&mut alice);
        drain(&mut bob);
        let shot = DocKey::parse("anim/shot").unwrap();
        let got = |msgs: &[Message], doc: &DocKey| {
            msgs.iter()
                .any(|m| matches!(m, Message::Updates { doc: d, .. } if d == doc))
        };

        // Not named: the listing decides.
        let root_log = bob.log_path(&root());
        seam::unlist(&[&root_log]);
        bob.send(updates(&b.v1, &b.snap1)).unwrap();
        assert!(!got(&drain(&mut alice), &root()), "not listed yet");
        seam::unlist(&[]);
        assert!(got(&drain(&mut alice), &root()), "listed");

        // Bob is present: the log he starts is named at once.
        bob.send(Message::Presence {
            client: ClientId::new("bob").unwrap(),
            seq: 1,
            ttl_ms: 15_000,
            state: Some(b"here".to_vec()),
        })
        .unwrap();
        let presence: Vec<_> = drain(&mut alice)
            .into_iter()
            .filter(|m| matches!(m, Message::Presence { .. }))
            .collect();
        assert_eq!(presence.len(), 1);
        let shot_log = bob.log_path(&shot);
        seam::unlist(&[&shot_log]);
        bob.send(Message::Updates {
            doc: shot.clone(),
            version: b.v1.clone(),
            data: b.snap1.clone(),
        })
        .unwrap();
        let read = drain(&mut alice);
        seam::unlist(&[]);
        assert!(got(&read, &shot), "read where Bob's presence says");
        let raw = fs::read(tmp.path().join(PRESENCE).join("bob.presence")).unwrap();
        let (records, _) = parse_records(&raw);
        assert!(
            matches!(
                Message::decode(records[0]).unwrap(),
                Message::Presence { seq: 1, .. }
            ),
            "a reader from before reads the first record, the presence"
        );
    }

    /// Our heartbeat goes into the `presence/` that `open` made, and never
    /// makes it: if the share went away right after `check_folder` looked
    /// and left an empty directory (an unmounted share's mount point),
    /// making it would put a folder there that hides under the next mount
    /// and keeps the folder from being moved back. So a `presence/` deleted
    /// underneath us fails the write and is not made again; the next
    /// `open` (the reconnect) makes it.
    #[test]
    fn a_heartbeat_does_not_make_the_presence_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let mut t = transport(tmp.path(), "a", quick());
        drain(&mut t);
        let presence = || Message::Presence {
            client: ClientId::new("a").unwrap(),
            seq: 1,
            ttl_ms: 15_000,
            state: Some(b"here".to_vec()),
        };
        let dir = tmp.path().join(PRESENCE);
        t.send(presence()).unwrap();
        assert!(dir.join("a.presence").is_file());
        fs::remove_dir_all(&dir).unwrap();
        assert!(not_found(t.send(presence())));
        assert!(!dir.exists(), "not made again");
        drop(t);
        let mut t = transport(tmp.path(), "a", quick());
        assert!(dir.is_dir(), "open makes it");
        t.send(presence()).unwrap();
        assert!(dir.join("a.presence").is_file());
    }
}

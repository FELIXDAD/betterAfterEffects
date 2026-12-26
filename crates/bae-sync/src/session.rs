//! [`SyncSession`]: the transport-independent half of the protocol.

use bae_model::ColdSort as _;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use bae_model::loro::{Counter, PeerID, VersionVector};
use bae_model::{StageEvent, UpdateParts};

use crate::client::ClientId;
use crate::docs::{DocSet, Imported};
use crate::error::SyncError;
use crate::presence::{PeerPresence, PresenceState, PresenceTable, initial_seq};
use crate::protocol::{BRANCHES_SINCE, DocKey, Message, PROTOCOL_VERSION};
use crate::transport::Transport;

/// Default of [`SessionConfig::max_backlog`] (and of `HubLimits::max_backlog`).
pub(crate) const DEFAULT_MAX_BACKLOG: usize = 16 << 20;

/// An update or a snapshot received and not (all) imported yet.
#[derive(Debug)]
struct Arrived {
    doc: DocKey,
    version: VersionVector,
    data: UpdateParts,
}

/// How many operations of updates are imported at once at least (a block), with
/// [`SessionConfig::import_budget`].
const MIN_STEP: usize = 128;

/// How many operations a second are imported, until it was measured, and at
/// most when something new begins to arrive: about what making and deleting
/// layers comes to. Dragging one is several times as fast, and says little about
/// what comes next.
const START_RATE: f64 = 1.6e5;

/// How much to import at once to fill most of `time`, at `rate`: that many
/// operations, and how long they should take.
fn import_step(time: Duration, rate: f64) -> (usize, f64) {
    let aim = time.as_secs_f64() * 0.8;
    (((aim * rate) as usize).max(MIN_STEP), aim)
}

/// The rate after `taken` operations of the `step` allowed took `took` seconds, not
/// the `aim`. After less than was allowed, that says nothing, unless it took
/// too long.
fn next_rate(rate: f64, (step, aim): (usize, f64), taken: usize, took: f64) -> f64 {
    if took > aim || taken * 2 >= step {
        let now = taken as f64 / took.max(1e-6);
        now.min(rate * 2.0).max(MIN_STEP as f64 / aim.max(1e-3))
    } else {
        rate
    }
}

/// What one pump received that is handled after its receive loop.
#[derive(Default)]
struct Incoming {
    /// Documents the remote asked a snapshot of. They are answered after the
    /// import (of this pump, or of a later one when more wait than
    /// `max_snapshots_per_pump`), so a snapshot holds everything that arrived
    /// before the request:
    /// the shared folder asks right after it delivered the records of our own log
    /// (on start, or re-delivered), and replaces that log with the answer.
    snapshot_requests: Vec<DocKey>,
}

/// At most this many entries per document in [`InFlight`] (more only pile up
/// while the remote's `Hello`s do not acknowledge ours); the oldest are merged.
const MAX_IN_FLIGHT: usize = 64;

/// Our data messages the remote may not have taken in yet, per document: for
/// each `Hello` of ours they followed (its `seq`, oldest first), our version
/// after the last of them. The first stays on its own (it shows whether the
/// remote had the document, see [`on_hello`](Self::on_hello)).
///
/// The remote's `Hello` with `ack: Some(k)` cannot show what we sent after our
/// `Hello` `k` (it may still be on its way), but should show everything we
/// sent before it: that arrived before our `Hello` `k`. So the last entry
/// before `k` is checked against its versions. If they do not include it,
/// something got lost (or could not be imported, or a reordering link has not
/// delivered it yet): the document is replaced, not kept, and everything it
/// lacks is sent again. Version vectors cannot describe a hole, so keeping
/// only the last send (whose version covers a lost one) would never send the
/// lost ops again as long as the sends go on, and the remote would keep the
/// later ones pending for want of them.
#[derive(Debug, Default)]
struct InFlight(BTreeMap<DocKey, Vec<(u64, VersionVector)>>);

impl InFlight {
    /// We sent `doc` up to `version` after our `Hello` `after`.
    fn sent(&mut self, doc: &DocKey, after: u64, version: &VersionVector) {
        let sends = self.0.entry(doc.clone()).or_default();
        let first_only = sends.len() == 1;
        match sends.last_mut() {
            Some((seq, v)) if *seq == after && !first_only => v.clone_from(version),
            _ => sends.push((after, version.clone())),
        }
        if sends.len() > MAX_IN_FLIGHT {
            // Merge the two oldest under the older `Hello`: the merged one is
            // checked against an earlier `ack` than it needs to be, so at
            // worst what is on its way is sent again.
            let (seq, _) = sends.remove(0);
            sends[0].0 = seq;
        }
    }

    /// The remote's `Hello` acknowledging our `Hello` `ack`: `remote` holds its
    /// versions and gets what may still be on its way added. `listed_before`:
    /// what the remote showed it has before this `Hello` (its last `Hello` and
    /// what it sent since).
    fn on_hello(
        &mut self,
        ack: u64,
        listed_before: Option<&BTreeMap<DocKey, VersionVector>>,
        remote: &mut BTreeMap<DocKey, VersionVector>,
    ) {
        self.0.retain(|doc, sends| {
            // A document it lists for the first time (a sublayer the app just
            // added) dropped what we sent while it did not have it: send it
            // again now, unless it took our first message (a hub creates the
            // document from it; the rest is still on its way).
            if let Some(have) = remote.get(doc)
                && !listed_before.is_some_and(|l| l.contains_key(doc))
                && !have.includes_vv(&sends[0].1)
            {
                return false;
            }
            let split = sends.partition_point(|(after, _)| *after < ack);
            if let Some((_, before)) = split.checked_sub(1).map(|i| &sends[i])
                && !remote.get(doc).is_some_and(|v| v.includes_vv(before))
            {
                return false;
            }
            sends.drain(..split);
            match sends.last() {
                Some((_, version)) => {
                    remote.entry(doc.clone()).or_default().merge(version);
                    true
                }
                None => false,
            }
        });
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

/// What the update of a document that did not fit in one message
/// ([`SyncError::MessageTooLarge`]) was made of: for each Loro peer whose ops
/// the remote lacked, how many of them it had, and the local version then.
/// Local edits only make the update larger, and so do the remote getting
/// other peers' ops (from collaborators) or losing some; it can only get
/// smaller once the remote has more ops of one of these peers (it got them
/// another way: a shared folder, another client of the hub). Until then
/// exporting it again (up to hundreds of MiB, on the thread that owns the
/// stage) would only fail again.
///
/// That holds as long as the local document still holds what did not fit:
/// its version only grows. A document replaced under the same key (a
/// sublayer deleted and created again) has a new history, and its update is
/// a different one: tried at once.
#[derive(Debug)]
struct TooLarge {
    lacked: Vec<(PeerID, Counter)>,
    /// The local version whose update did not fit.
    local: VersionVector,
}

impl TooLarge {
    fn new(local: &VersionVector, known: &VersionVector) -> Self {
        let lacked = local
            .iter()
            .filter_map(|(peer, &end)| {
                let had = counter(known, peer);
                (end.max(0) > had).then_some((*peer, had))
            })
            .collect();
        TooLarge {
            lacked,
            local: local.clone(),
        }
    }

    /// Whether the update may have become smaller now that the local
    /// document is at `local` and the remote has `known`: the remote has
    /// more of the ops it lacked, or the document is not the one that did
    /// not fit (it was replaced).
    fn may_fit(&self, local: &VersionVector, known: &VersionVector) -> bool {
        !local.includes_vv(&self.local)
            || self
                .lacked
                .iter()
                .any(|(peer, had)| counter(known, peer) > *had)
    }
}

/// How many ops of `peer` `vv` includes.
fn counter(vv: &VersionVector, peer: &PeerID) -> Counter {
    vv.get(peer).copied().unwrap_or(0).max(0)
}

/// Settings of a [`SyncSession`].
#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub client: ClientId,
    /// Re-announce our versions this often so the remote can resend anything that
    /// got lost. `None`: only on connect and when a new document appears (enough
    /// for the shared folder, which never loses data). The remote's `Hello`s
    /// then cannot acknowledge a later `Hello` of ours, which a lost send
    /// needs to be sent again, so nothing we send is kept as on its way (see
    /// [`Message::Hello`]'s `ack`): each of the remote's `Hello`s replaces
    /// what we think it has, and a transfer that outlasts its hello interval
    /// is sent again.
    pub hello_interval: Option<Duration>,
    /// At most this many received messages are handled per [`SyncSession::pump`],
    /// so one pump never stalls the thread that owns the stage for long.
    pub max_messages_per_pump: usize,
    /// About how long one [`SyncSession::pump`] imports what arrived
    /// (measured, not a limit: at least one block of an update is imported
    /// each time). A large update, hundreds of layers somebody pasted, is
    /// taken in over several pumps, and the document holds a part of it in
    /// between; a snapshot is imported as a whole. The link should hand over
    /// updates in small blocks, and snapshots of documents that have something
    /// as such updates ([`Message::in_small_blocks`]:
    /// [`crate::ThreadedTransport`] does).
    /// [`SyncSession::is_importing`] says that something is left: then pump
    /// again soon ([`crate::Connection`] does). `None`, the default:
    /// everything is imported at once.
    pub import_budget: Option<Duration>,
    /// At most this many `SnapshotRequest`s are answered per
    /// [`SyncSession::pump`] (at least one): each answer exports a whole
    /// document on the thread that owns the stage, and a shared folder asks
    /// for many at once after a NAS hiccup (a repair for every document whose
    /// write failed) or a compaction. The rest wait in the session, oldest
    /// first, and are answered on the next pumps, or all at once by
    /// [`SyncSession::flush`] before the link closes; none that can be
    /// answered is dropped (a request taken off the transport is in no other
    /// queue, and the folder may not ask again soon). Requests that would not
    /// be answered (a document we do not have, or no `send_data`) are not
    /// kept, so the queue holds each of our documents at most once, whatever
    /// the remote sends. [`SyncSession::pending_snapshot_requests`] says how
    /// many wait: pump again soon while it is not zero ([`crate::Connection`]
    /// does). [`SyncSession::reset`] drops them with the link. Default 2.
    pub max_snapshots_per_pump: usize,
    /// Send local changes at most this often. Zero sends on every pump; the shared
    /// folder uses a few hundred milliseconds so a drag does not become dozens of
    /// SMB appends per second. What it holds back waits for a later pump: call
    /// [`SyncSession::flush`] before closing the link.
    pub min_send_interval: Duration,
    /// Re-send our presence this often while nothing changes (heartbeat).
    pub presence_heartbeat: Duration,
    /// Others drop us after this long without a heartbeat (sent along with each
    /// update, so receivers do not need to agree on it).
    pub presence_ttl: Duration,
    /// Flow control: no document data is sent while more than this many bytes
    /// wait in the transport ([`Transport::backlog`]: a hub connection whose
    /// peer reads slowly, a queue a background thread has not written yet).
    /// Receiving, `Hello`s, presence and snapshot answers go on; an answer
    /// first sends the document's ops the remote is not known to have as an
    /// update, those held back here included, so it may be two messages.
    /// Once it drained, sending goes on with the document it stopped at, so
    /// every document gets its turn. Checked before each document, so one
    /// message of any size goes out when the backlog is below this (a
    /// newcomer's first sync of a large sublayer): at most this plus one
    /// message waits, besides snapshot answers.
    ///
    /// It bounds memory: without it, everything the peer lacks is queued at
    /// once (a newcomer joining a large project over a VPN). Resends are
    /// another matter: a peer's `Hello` that acknowledges ours does not make
    /// us queue again what is on its way (the in-flight records, see
    /// [`Message::Hello`]'s `ack`). One that does not (an older peer, or our
    /// `hello_interval` is `None`) makes us queue everything the peer lacks
    /// once more; flow control limits that to once per drained backlog
    /// instead of once per `Hello`. `crate::Connection::close` sends what it
    /// flushes with this flow control, on its closing thread.
    ///
    /// [`SyncSession::flush`] ignores it. `None`: no flow control. Default
    /// 16 MiB, the hub link's default `HubLimits::max_backlog`.
    pub max_backlog: Option<usize>,
    /// Send document data (`Updates`, and `Snapshot` answers to snapshot
    /// requests; also not on [`flush`](SyncSession::flush)). `false` on a link
    /// that may not write: a hub connection with a read-only token (the
    /// handshake's `x-bae-access: read`, `HubTransport::access`; `GET
    /// /v1/status` says `"access": "read"`), a shared folder this user cannot
    /// write ([`crate::DirTransport::open_read_only`]). [`crate::Connection`]
    /// sets it from the access the remote granted. The hub drops such data
    /// anyway, and takes only small messages from read-only connections (its
    /// `read_only_max_incoming`, which it tells the client in the
    /// handshake): sending them anyway costs the export and the transfer
    /// after every `Hello` of the hub and every reconnect, and a document
    /// over that limit is skipped as too large (a client that does not read
    /// the hub's limit, an older build, is dropped each time). `Hello`s, presence and
    /// receiving go on as usual; local edits stay local
    /// ([`unsynced`](SyncSession::unsynced) keeps listing them, nothing counts
    /// as on its way). Default `true`.
    pub send_data: bool,
}

impl SessionConfig {
    pub fn new(client: ClientId) -> Self {
        SessionConfig {
            client,
            hello_interval: Some(Duration::from_secs(5)),
            max_messages_per_pump: 256,
            import_budget: None,
            max_snapshots_per_pump: 2,
            min_send_interval: Duration::ZERO,
            presence_heartbeat: Duration::from_secs(5),
            presence_ttl: Duration::from_secs(20),
            max_backlog: Some(DEFAULT_MAX_BACKLOG),
            send_data: true,
        }
    }
}

/// What one [`SyncSession::pump`] did.
#[derive(Debug, Default)]
pub struct PumpOutcome {
    /// Events of remote imports into the stage, in order.
    pub events: Vec<StageEvent>,
    pub received: usize,
    pub sent: usize,
    /// Documents the remote has that the local set does not (e.g. a sublayer a
    /// collaborator created). Once the document exists locally the session asks
    /// the remote for its contents.
    pub unknown_docs: Vec<DocKey>,
    /// Problems with single messages or documents; the link is still usable:
    /// received data that could not be imported (corrupt payload, model
    /// error), a document that could not be exported, one whose changes do
    /// not fit in one message on this link ([`SyncError::MessageTooLarge`]:
    /// reported when skipped, then not exported again until the update may
    /// have become smaller or after [`SyncSession::reset`], and reported
    /// again if that retry does not fit either, see
    /// [`SyncSession::too_large`]; a snapshot answer that does not fit is
    /// reported once per link), or our presence that does not fit (no
    /// `doc`; not sent until it changes, reported again only after one
    /// fitted).
    pub errors: Vec<SyncError>,
    /// Someone came online, went offline or changed their presence.
    pub presence_changed: bool,
    /// Presence messages received, for the relay to forward.
    pub(crate) presence_received: Vec<Message>,
}

/// Running totals of a session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub messages_sent: u64,
    pub messages_received: u64,
    /// Bytes of document data handed to the transport, also of sends that
    /// failed; not of those it refused as too large
    /// ([`SyncError::MessageTooLarge`]: nothing was sent).
    pub bytes_sent: u64,
    pub bytes_received: u64,
    /// Payloads imported into a document.
    pub imports: u64,
    /// Payloads skipped because the document already had everything in them.
    pub redundant: u64,
    /// Times document data was held back because the transport's backlog was
    /// over [`SessionConfig::max_backlog`].
    pub held_back: u64,
}

/// Keeps a [`DocSet`] in sync with one remote over a [`Transport`].
///
/// The session remembers, per document, which version the remote is known to
/// have. Every [`pump`](Self::pump) imports what arrived and sends the ops the
/// remote is missing. CRDT imports are idempotent and order-independent, so the
/// only repair needed for lost messages is the periodic `Hello`, which resets that
/// knowledge to what the remote really has (keeping what may still be on its
/// way, see [`Message::Hello`]'s `ack`).
#[derive(Debug)]
pub struct SyncSession {
    config: SessionConfig,
    /// What the remote has, per document. `None` until its first `Hello`: before
    /// that we do not know what to send. Includes what we handed to the
    /// transport, which may still be on its way.
    remote: Option<BTreeMap<DocKey, VersionVector>>,
    /// What the remote showed it has: its last `Hello`, plus what it sent us
    /// since. [`forget_unconfirmed`](Self::forget_unconfirmed) goes back to it.
    confirmed: Option<BTreeMap<DocKey, VersionVector>>,
    /// What we sent that may still be on its way: the remote's `Hello`s do
    /// not undo it.
    in_flight: InFlight,
    /// The `seq` of our last `Hello` (never reset, so it keeps growing).
    hello_seq: u64,
    /// The highest `seq` of the remote's `Hello`s on this link (our `ack`).
    remote_hello_seq: u64,
    /// The same when last everything received was imported.
    imported_hello_seq: u64,
    /// Received and not imported yet, the oldest first
    /// ([`SessionConfig::import_budget`]). Kept over a [`reset`](Self::reset):
    /// what arrived is imported whatever became of its link.
    arrived: VecDeque<Arrived>,
    /// How many operations are imported in a second, by how long the last ones
    /// of what is arriving took.
    import_rate: f64,
    remote_client: Option<ClientId>,
    remote_protocol: Option<u32>,
    last_hello: Option<Instant>,
    last_send: Option<Instant>,
    /// Documents announced in our last `Hello`.
    announced: BTreeSet<DocKey>,
    /// Flow control stopped before this document: the next send starts here.
    next_doc: Option<DocKey>,
    /// Snapshot requests taken off the transport and not answered yet
    /// ([`SessionConfig::max_snapshots_per_pump`]), oldest first, each
    /// document once and only documents we have (so never more than we have
    /// documents).
    snapshot_requests: VecDeque<DocKey>,
    /// Documents whose update did not fit in one message: not exported again
    /// until it may have become smaller (see [`TooLarge`]), or a new link takes
    /// more than the one it did not fit on (the number). A connection that
    /// keeps dropping would export it again each time (#1056).
    too_large: BTreeMap<DocKey, (TooLarge, usize)>,
    /// Documents whose snapshot did not fit in one message, with the local
    /// version then: a snapshot is the whole history plus the current state
    /// and seldom gets smaller, so their snapshot requests are not answered
    /// (nor kept) until a new link takes more than the one it did not fit on
    /// (the number), or until the document is replaced (its version no longer
    /// includes this one, see [`TooLarge`]), rather than exporting the whole
    /// document again on every request.
    snapshot_too_large: BTreeMap<DocKey, (VersionVector, usize)>,
    /// Nothing was exchanged on this link yet: what did not fit on the last one
    /// has not been held against what this one takes.
    new_link: bool,
    /// Documents whose update could not be exported at all (the document
    /// set failed, e.g. Loro cannot encode that much, spec 4.2): not
    /// exported again until it may have become smaller (the remote has more
    /// of the ops it lacked, or the document was replaced, see
    /// [`TooLarge`]). Each attempt encodes up to the whole document on the
    /// thread that owns the stage before it fails, and nothing else makes
    /// it succeed: without this every send (a shared folder's every 300 ms)
    /// tried again. Kept across [`reset`](Self::reset): a new link does not
    /// make it smaller. Also those a shared folder could not write
    /// ([`not_taken`](Self::not_taken)).
    update_unexportable: BTreeMap<DocKey, TooLarge>,
    /// Documents whose snapshot could not be exported at all, with the
    /// local version then: a snapshot is the whole history and only grows,
    /// so their snapshot requests are not answered (nor kept) while the
    /// document still includes that version, also on later links. A shared
    /// folder asks again for a repair snapshot every minute, each answer
    /// encoding the whole document before it failed again (spec 4.2).
    snapshot_unexportable: BTreeMap<DocKey, VersionVector>,
    stats: SyncStats,
    presence: Option<PresenceState>,
    presence_dirty: bool,
    /// A "left" message is due.
    presence_leave: bool,
    presence_seq: u64,
    last_presence: Option<Instant>,
    /// Our presence did not fit in one message on this link
    /// ([`SyncError::MessageTooLarge`], reported once): heartbeats are not
    /// sent, a changed presence is tried again (reported again only after
    /// one fitted) and `reset` clears it.
    presence_too_large: bool,
    peers: PresenceTable,
    /// Documents this link carried: the remote listed them, sent them, or
    /// was sent them. Those retired ([`DocSet::retired`]) the transport is
    /// told to forget, once (`forgotten`). Not `remote`: a remote's `Hello`
    /// replaces it, and a folder that answers ours before writing what
    /// followed it does not list what we just sent.
    link_docs: BTreeSet<DocKey>,
    /// Retired documents of `link_docs` the transport was told to forget.
    forgotten: BTreeSet<DocKey>,
}

impl SyncSession {
    pub fn new(config: SessionConfig) -> Self {
        SyncSession {
            config,
            remote: None,
            confirmed: None,
            in_flight: InFlight::default(),
            hello_seq: 0,
            remote_hello_seq: 0,
            imported_hello_seq: 0,
            arrived: VecDeque::new(),
            import_rate: START_RATE,
            remote_client: None,
            remote_protocol: None,
            last_hello: None,
            last_send: None,
            announced: BTreeSet::new(),
            next_doc: None,
            snapshot_requests: VecDeque::new(),
            too_large: BTreeMap::new(),
            snapshot_too_large: BTreeMap::new(),
            new_link: true,
            update_unexportable: BTreeMap::new(),
            snapshot_unexportable: BTreeMap::new(),
            stats: SyncStats::default(),
            presence: None,
            presence_dirty: false,
            presence_leave: false,
            presence_seq: initial_seq(),
            last_presence: None,
            presence_too_large: false,
            peers: PresenceTable::default(),
            link_docs: BTreeSet::new(),
            forgotten: BTreeSet::new(),
        }
    }

    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    /// Change settings (takes effect on the next pump; the client ID should not
    /// change while connected).
    pub fn config_mut(&mut self) -> &mut SessionConfig {
        &mut self.config
    }

    pub fn client(&self) -> &ClientId {
        &self.config.client
    }

    /// The remote's client ID, once it said hello.
    pub fn remote_client(&self) -> Option<&ClientId> {
        self.remote_client.as_ref()
    }

    /// Protocol version the remote announced.
    pub fn remote_protocol(&self) -> Option<u32> {
        self.remote_protocol
    }

    /// The documents of `docs` this remote is offered: branch documents only
    /// once it said it knows them (an older peer drops a whole `Hello` that
    /// lists one). When its `Hello` arrives they count as new documents, so
    /// another `Hello` lists them right away.
    fn offered(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        let branches = self.remote_protocol.is_some_and(|p| p >= BRANCHES_SINCE);
        let mut keys = docs.doc_keys();
        if !branches {
            keys.retain(|k| !k.is_branch());
        }
        keys.retain(|k| !docs.retired(k));
        keys
    }

    /// The remote said a protocol older than [`BRANCHES_SINCE`] (a hub that
    /// was not upgraded): branch documents are never sent on this link, and
    /// no retry or reconnect to such a remote sends them (spec 5.7).
    /// [`unsynced`](Self::unsynced) then counts a branch document only if it
    /// holds ops the remote does not have in the main line's document of
    /// the same sublayer: edits on the branch. False until the remote's
    /// `Hello` (and after [`reset`](Self::reset) until the next one); after
    /// [`forget_unconfirmed`](Self::forget_unconfirmed) still the old
    /// link's.
    pub fn withholds_branches(&self) -> bool {
        self.remote_protocol.is_some_and(|p| p < BRANCHES_SINCE)
    }

    /// The document whose version on the remote tells whether it has the ops
    /// of `key`: `key` itself, except for a branch document a remote too old
    /// for branches never gets ([`withholds_branches`](Self::withholds_branches)).
    /// Its ops can only be on that remote in the main line's document of the
    /// same sublayer: those from before the branch's base, and the branch's
    /// own once merged into main. Edits on a branch are ops of peers main
    /// does not have otherwise: a branch writes with its own peers (spec
    /// 5.7, [`crate::fork`]).
    fn remote_key<'k>(&self, key: &'k DocKey) -> Cow<'k, DocKey> {
        if key.is_branch()
            && self.withholds_branches()
            && let Some((_, id)) = key.line_sublayer()
        {
            return Cow::Owned(DocKey::sublayer(id));
        }
        Cow::Borrowed(key)
    }

    /// Whether the remote has said hello (we know what it has).
    pub fn is_connected(&self) -> bool {
        self.remote.is_some()
    }

    pub fn stats(&self) -> &SyncStats {
        &self.stats
    }

    /// Publish our presence (sent on the next pump, then as a heartbeat).
    pub fn set_presence(&mut self, state: PresenceState) {
        if self.presence.as_ref() != Some(&state) {
            self.presence = Some(state);
            self.presence_dirty = true;
            self.presence_leave = false;
        }
    }

    /// Our current presence.
    pub fn local_presence(&self) -> Option<&PresenceState> {
        self.presence.as_ref()
    }

    /// Tell the others we left (sent on the next pump). Call before closing.
    pub fn clear_presence(&mut self) {
        if self.presence.take().is_some() {
            self.presence_leave = true;
        }
    }

    /// Everyone else who is online, by client ID.
    pub fn presence(&self) -> Vec<PeerPresence> {
        self.peers.peers()
    }

    /// Others who declared they are editing `path` (or an ancestor or descendant
    /// of it): show a hint, do not block.
    pub fn editing_by_others(&self, path: &bae_model::PrimPath) -> Vec<PeerPresence> {
        self.peers
            .peers()
            .into_iter()
            .filter(|p| p.is_editing(path))
            .collect()
    }

    /// Forget what the remote has, e.g. after reconnecting to a hub. The next pump
    /// says hello again and nothing is sent until the remote answers. Snapshot
    /// requests of the old link that are still waiting are dropped. Documents
    /// that did not fit in one message on it are tried again only if the new
    /// link takes larger ones ([`too_large`](Self::too_large)), those that
    /// could not be exported at all are not: a new link does not make them
    /// smaller.
    ///
    /// Presence starts over too: our own goes out again on the next pump (the
    /// new link has not seen it), and who is online is whatever the new link
    /// reports. The next sequence number skips the one a hub uses to announce
    /// our departure when the old connection dropped (last seen + 1), so the
    /// others see us again at once.
    pub fn reset(&mut self) {
        self.remote = None;
        self.confirmed = None;
        self.in_flight.clear();
        self.remote_hello_seq = 0;
        self.imported_hello_seq = 0;
        self.remote_client = None;
        self.remote_protocol = None;
        self.last_hello = None;
        self.announced.clear();
        self.next_doc = None;
        // The old link's requests: a new link asks for what it needs itself.
        self.snapshot_requests.clear();
        self.new_link = true;
        self.presence_dirty = self.presence.is_some();
        self.presence_too_large = false;
        self.presence_seq = (self.presence_seq + 1).max(initial_seq());
        self.peers = PresenceTable::default();
        self.link_docs.clear();
        self.forgotten.clear();
    }

    /// The link failed: what was handed to it may never have arrived. From
    /// now on only what the remote showed it has counts as synced (its last
    /// `Hello` and what it sent since), so [`unsynced`](Self::unsynced) reports
    /// edits that were sent but not confirmed. The next link needs
    /// [`reset`](Self::reset) as usual.
    pub fn forget_unconfirmed(&mut self) {
        self.remote = self.confirmed.clone();
        self.in_flight.clear();
    }

    /// What the remote showed it has, per document: its last `Hello`, plus what
    /// it sent since. Not what we sent it: that may still be on its way, or
    /// lost ([`unsynced`](Self::unsynced) covers it). `None` until it said
    /// hello (after [`reset`](Self::reset), until it says hello again). After
    /// [`forget_unconfirmed`](Self::forget_unconfirmed) (the link failed) it
    /// stays what the old link showed until the next `reset`.
    pub fn remote_versions(&self) -> Option<&BTreeMap<DocKey, VersionVector>> {
        self.confirmed.as_ref()
    }

    /// Whether we have everything the remote showed it has
    /// ([`remote_versions`](Self::remote_versions)): it said hello since the
    /// last [`reset`](Self::reset), and every document of `docs` it listed is
    /// included in the local version. Documents `docs` does not hold (reported
    /// in [`PumpOutcome::unknown_docs`]) are not waited for.
    ///
    /// Reads what the remote confirmed, not what we count as sent (which also
    /// holds what we handed to the link, and what may still be on its way,
    /// see [`Message::Hello`]'s `ack`): the question is whether we imported
    /// what the remote has, and what we sent is part of our own version
    /// anyway, so the answer is the same either way; the confirmed versions
    /// say so without relying on it.
    ///
    /// After a reconnect (`reset`, then pumps), the first time this holds is when
    /// to call `ConflictTracker::caught_up`. Hub: its `Hello` lists everything it
    /// has and comes before the updates, so this waits for them. Shared folder:
    /// `DirTransport` answers our `Hello` by reading the folder again and queues
    /// its own after the records it read, so this holds once everything the
    /// folder had at that moment has been received, however many pumps that
    /// takes. Between a link failure and the next `reset` it still answers for
    /// the old link: with [`crate::Connection`], which resets the session when
    /// it adopts a new link, ask it only while `Connection::is_online` (the new
    /// remote said hello).
    ///
    /// It can stay false for the whole link: [`behind`](Self::behind) lists
    /// the documents it waits for, and why one may never come (e.g. the
    /// remote cannot send it in one message). So do not wait for it forever
    /// (`ConflictConfig::catch_up_timeout`, `ConflictTracker::cancel_offline`).
    pub fn is_caught_up(&self, docs: &dyn DocSet) -> bool {
        self.confirmed.is_some() && self.behind(docs).is_empty()
    }

    /// Documents of `docs` the remote showed it has ops of that the local
    /// version lacks ([`remote_versions`](Self::remote_versions)): what
    /// [`is_caught_up`](Self::is_caught_up) waits for. Empty before the
    /// remote said hello. Documents `docs` does not hold are not listed
    /// ([`PumpOutcome::unknown_docs`]).
    ///
    /// Usually they are on their way (a first sync, data the remote's flow
    /// control holds back) and leave the list as they arrive. That can take
    /// as long as the transfer: the remote sends one document after another,
    /// and a large layer is one message (200 MB over 10 Mbit/s is about three
    /// minutes), so on a first sync of a large project over a slow link
    /// documents stay listed for minutes. One that stays listed may not be
    /// coming on this link, and only the remote knows why: its changes do
    /// not fit in one message to us (spec 2.4: a sublayer over the hub's
    /// message limit, which the hub skips for this client and only logs;
    /// nothing tells this side), or what it sent did not import here
    /// ([`PumpOutcome::errors`]), or Loro holds ops back for missing
    /// dependencies. This side cannot tell those from a slow transfer.
    /// Meanwhile a `crate::Connection` still shows online and nothing
    /// unsynced (that is about local edits). So show listed documents as
    /// "not received yet" while online. Lack of progress is a hint at best:
    /// [`SyncStats::bytes_received`] grows only when a whole message has
    /// arrived, and a large layer is one message, so it stays flat for the
    /// whole of that transfer (up to the hub's `max_message`, 256 MiB, over
    /// the link's speed: about 7 minutes at 5 Mbit/s). Only the hub knows
    /// that it skipped a document, and logs it.
    pub fn behind(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        let Some(remote) = &self.confirmed else {
            return Vec::new();
        };
        remote
            .iter()
            .filter(|(key, theirs)| {
                docs.version(key)
                    .is_some_and(|ours| !ours.includes_vv(theirs))
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Snapshot requests of the remote waiting for an answer
    /// ([`SessionConfig::max_snapshots_per_pump`]): pump again soon while this
    /// is not zero.
    pub fn pending_snapshot_requests(&self) -> usize {
        self.snapshot_requests.len()
    }

    /// Whether some of what was received is not imported yet
    /// ([`SessionConfig::import_budget`]): then pump again soon.
    pub fn is_importing(&self) -> bool {
        !self.arrived.is_empty()
    }

    /// Import all that was received, however long it takes (before the link
    /// closes, or the documents are gone).
    pub fn finish_import(&mut self, docs: &mut dyn DocSet) -> PumpOutcome {
        let mut out = PumpOutcome::default();
        self.import(docs, None, &mut out);
        out
    }

    /// Documents with local ops the remote is not known to have yet ("unsynced
    /// changes"). Everything counts as unsynced before the remote said hello,
    /// and so does a document whose changes do not fit in one message
    /// ([`too_large`](Self::too_large)): nothing of it was sent.
    ///
    /// A remote too old for branches never gets branch documents
    /// ([`withholds_branches`](Self::withholds_branches)). A branch
    /// document counts then if it holds ops that remote does not have of the
    /// main line's document of the same sublayer: edits on the branch, which
    /// are only here and no retry sends (leaving must warn). A branch made
    /// from main and never edited holds only main's history up to its base,
    /// and one merged into main holds nothing main lacks: neither counts
    /// once main is synced. Compared with the branch's own key, as before,
    /// every branch counted for good, edited or not.
    pub fn unsynced(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        docs.doc_keys()
            .into_iter()
            .filter(|key| {
                if docs.retired(key) {
                    return false;
                }
                let Some(local) = docs.version(key) else {
                    return false;
                };
                if local.is_empty() {
                    return false;
                }
                match &self.remote {
                    None => true,
                    Some(r) => !r
                        .get(&*self.remote_key(key))
                        .is_some_and(|k| k.includes_vv(&local)),
                }
            })
            .collect()
    }

    /// Our presence did not fit in one message on this link
    /// ([`SyncError::MessageTooLarge`] without a document, reported once in
    /// [`PumpOutcome::errors`]): it is not sent, so the others see our last
    /// presence that fitted until it expires, then not us. False again once
    /// a smaller one went out, after we cleared it, or after
    /// [`reset`](Self::reset). A changed presence that still does not fit
    /// is not reported again, so show this state (e.g. "others cannot see
    /// your selection: it is too large") rather than one notice per error.
    pub fn presence_too_large(&self) -> bool {
        self.presence_too_large && self.presence.is_some()
    }

    /// Documents of `docs` with changes the remote lacks that are not sent
    /// because they do not fit in one message on this link
    /// ([`Transport::max_message_size`], [`SyncError::MessageTooLarge`]; e.g.
    /// a sublayer over a hub's message limit). They are also in
    /// [`unsynced`](Self::unsynced). Each was reported in
    /// [`PumpOutcome::errors`] when skipped; it is exported again only once
    /// the remote has more of the ops it lacked (it got them another way), or
    /// a link takes larger messages than the one it did not fit on, and
    /// reported again if it still does not fit. A snapshot answer that does
    /// not fit is not listed (the remote usually has everything then): it is
    /// only reported, once. Local edits only make the update larger, so they
    /// do not make it try again. A document replaced under the same key
    /// (a sublayer deleted and created again) is not listed: it is another
    /// document, tried on the next send.
    ///
    /// Also listed: documents whose update could not be exported at all
    /// (the document set failed, e.g. Loro cannot encode that much). They
    /// are tried again only once the remote has more of the ops they lacked
    /// or the document was replaced, also after `reset` (a new link does not
    /// make them smaller), and each failure is reported once. After a
    /// reconnect also those a shared folder could not write before.
    pub fn too_large(&self, docs: &dyn DocSet) -> Vec<DocKey> {
        let updates = self.too_large.iter().map(|(key, (memo, _))| (key, memo));
        let mut keys: Vec<DocKey> = updates
            .chain(&self.update_unexportable)
            .filter(|(key, memo)| {
                docs.version(key).is_some_and(|local| {
                    local.includes_vv(&memo.local)
                        && !self
                            .remote
                            .as_ref()
                            .and_then(|r| r.get(*key))
                            .is_some_and(|known| known.includes_vv(&local))
                })
            })
            .map(|(key, _)| key.clone())
            .collect();
        keys.cold_sort();
        keys.dedup();
        keys
    }

    /// Whether `doc`'s snapshot is taken not to fit in one message on this
    /// link: it did not, and the document is still the one it was then (it
    /// seldom gets smaller, see `snapshot_too_large`).
    fn snapshot_too_large(&self, docs: &dyn DocSet, doc: &DocKey) -> bool {
        let still = |then: &VersionVector| {
            docs.version(doc)
                .is_some_and(|local| local.includes_vv(then))
        };
        (self.snapshot_too_large.get(doc)).is_some_and(|(then, _)| still(then))
            || self.snapshot_unexportable.get(doc).is_some_and(still)
    }

    /// Whether `doc`'s update from `known` to `local` is taken not to fit in
    /// one message on this link, or not to be exportable at all, as it did
    /// not and cannot have become smaller since (see [`TooLarge`]).
    fn may_not_fit(&self, doc: &DocKey, local: &VersionVector, known: &VersionVector) -> bool {
        let update = self.too_large.get(doc).map(|(memo, _)| memo);
        (update.into_iter().chain(self.update_unexportable.get(doc)))
            .any(|memo| !memo.may_fit(local, known))
    }

    /// The first exchange on a link: what did not fit on the last one is tried again
    /// where this one takes more. One that says no limit may have one.
    fn forget_what_may_fit(&mut self, takes: Option<usize>) {
        if std::mem::take(&mut self.new_link) {
            let small = |max: usize| takes.is_some_and(|takes| takes <= max);
            self.too_large.retain(|_, (_, max)| small(*max));
            self.snapshot_too_large.retain(|_, (_, max)| small(*max));
        }
    }

    /// The link took `doc`'s update and could not write it, as it is larger
    /// than a record of a shared folder's log
    /// ([`LinkNotes::updates_too_large`](crate::LinkNotes::updates_too_large)).
    /// The next link to that folder could not either: remembered like an
    /// update that could not be exported at all. Without this every reconnect
    /// exported it again, more than 1 GiB, on the thread that owns the stage
    /// (#1056).
    pub(crate) fn not_taken(&mut self, docs: &dyn DocSet, doc: &DocKey) {
        if self.update_unexportable.contains_key(doc) {
            return;
        }
        let nothing = VersionVector::default();
        let known = self.confirmed.as_ref().and_then(|c| c.get(doc));
        if let Some(local) = docs.version(doc) {
            let memo = TooLarge::new(&local, known.unwrap_or(&nothing));
            self.update_unexportable.insert(doc.clone(), memo);
        }
    }

    /// Exchange messages without blocking: say hello when due, import what
    /// arrived, send what the remote lacks. Call it after local edits and whenever
    /// the transport signals incoming data (or on a timer).
    ///
    /// Errors are transport failures; the link must be re-established (then call
    /// [`reset`](Self::reset)). So is a `Hello` that does not fit in one
    /// message on the link ([`SyncError::MessageTooLarge`] with no `doc`),
    /// which the link cannot do without; document data and our presence that
    /// do not fit are only skipped (in [`PumpOutcome::errors`]). Payloads received before the failure are still
    /// imported (their [`StageEvent`]s reach `Stage::subscribe` listeners; the
    /// outcome itself is lost with the error), and snapshot requests received
    /// before it are still kept and answered (at most
    /// [`SessionConfig::max_snapshots_per_pump`] per pump, the rest on later
    /// pumps). Problems with single messages are in
    /// [`PumpOutcome::errors`].
    pub fn pump(
        &mut self,
        docs: &mut dyn DocSet,
        transport: &mut dyn Transport,
    ) -> Result<PumpOutcome, SyncError> {
        self.pump_at(docs, transport, Instant::now())
    }

    /// [`pump`](Self::pump) with an explicit clock (simulations, tests).
    pub fn pump_at(
        &mut self,
        docs: &mut dyn DocSet,
        transport: &mut dyn Transport,
        now: Instant,
    ) -> Result<PumpOutcome, SyncError> {
        let mut out = PumpOutcome::default();
        let done = self.exchange(docs, transport, now, &mut out);
        if done.is_err() {
            self.import(docs, None, &mut out);
        }
        done.map(|()| out)
    }

    fn exchange(
        &mut self,
        docs: &mut dyn DocSet,
        transport: &mut dyn Transport,
        now: Instant,
        out: &mut PumpOutcome,
    ) -> Result<(), SyncError> {
        self.forget_what_may_fit(transport.max_message_size());
        let hello = self.maybe_hello(docs, transport, now, out);
        let mut incoming = Incoming::default();
        let received = self.receive(docs, transport, &mut incoming, now, out);
        // Import what arrived even when the link failed part-way (a periodic
        // `Hello` that could not be sent included): the remote counts it as
        // delivered (a client that sends its last edits and closes at once must
        // not lose them), and the CRDT import does not need the link. All of it
        // then, and when a snapshot is wanted of a document that may only come
        // with it.
        let whole = received.is_err()
            || (incoming.snapshot_requests.iter()).any(|doc| docs.version(doc).is_none());
        let budget = self.config.import_budget.filter(|_| !whole);
        self.import(docs, budget, out);
        self.forget_retired(docs, transport);
        // Keep every request taken off the transport that `send_snapshot`
        // answers (a request taken here is in no queue any more, and the
        // remote may not ask again soon: the shared folder asks again for a
        // compaction only once the log doubled) and answer the oldest few,
        // even when the link failed or an earlier answer did. The first error
        // is returned. The others cost nothing to drop, and keeping them
        // would let a remote grow the queue without bound (after the import,
        // so a document that arrived in this pump counts).
        for doc in incoming.snapshot_requests {
            if self.config.send_data
                && docs.version(&doc).is_some()
                && !docs.retired(&doc)
                && !self.snapshot_too_large(docs, &doc)
                && !self.snapshot_requests.contains(&doc)
            {
                self.snapshot_requests.push_back(doc);
            }
        }
        let mut answered = Ok(());
        // Not before all that arrived is in the documents: see `Incoming`.
        let answers = match self.arrived.is_empty() {
            true => self.config.max_snapshots_per_pump.max(1),
            false => 0,
        };
        for _ in 0..answers {
            let Some(doc) = self.snapshot_requests.pop_front() else {
                break;
            };
            let r = self.send_snapshot(docs, transport, doc, out);
            answered = answered.and(r);
        }
        hello?;
        received?;
        answered?;
        out.presence_changed |= self.peers.expire(now);
        self.maybe_presence(transport, now, out)?;
        // A document that appeared since the last hello (created locally, or the
        // app added a sublayer the remote told us about): announce it so the
        // remote sends its contents.
        self.maybe_hello(docs, transport, now, out)?;
        let send_due = self
            .last_send
            .is_none_or(|t| now.saturating_duration_since(t) >= self.config.min_send_interval);
        if send_due && self.send_missing(docs, transport, true, out)? {
            self.last_send = Some(now);
        }
        Ok(())
    }

    /// Answer every snapshot request still waiting (whatever
    /// [`SessionConfig::max_snapshots_per_pump`]), then send every document's
    /// ops the remote is not known to have right now, ignoring
    /// `min_send_interval` and `max_backlog`. Nothing is received and no
    /// `Hello` or presence goes out. Call it after the last
    /// [`pump`](Self::pump) before closing a link whose sends may be held
    /// back, or the last edits never leave, nor the answers a shared folder
    /// waits for (a repair snapshot after a failed write). Sends nothing
    /// before the remote's first `Hello` (we do not know what it has), and
    /// nothing without [`SessionConfig::send_data`].
    ///
    /// Only [`PumpOutcome::sent`] and [`PumpOutcome::errors`] are filled in.
    /// Errors are transport failures, as in [`pump`](Self::pump).
    pub fn flush(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
    ) -> Result<PumpOutcome, SyncError> {
        self.flush_at(docs, transport, Instant::now())
    }

    /// [`flush`](Self::flush) with an explicit clock (it restarts the
    /// `min_send_interval` wait).
    pub fn flush_at(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
        now: Instant,
    ) -> Result<PumpOutcome, SyncError> {
        let mut out = PumpOutcome::default();
        let mut answered = Ok(());
        while self.arrived.is_empty()
            && let Some(doc) = self.snapshot_requests.pop_front()
        {
            let r = self.send_snapshot(docs, transport, doc, &mut out);
            answered = answered.and(r);
        }
        answered?;
        if self.send_missing(docs, transport, false, &mut out)? {
            self.last_send = Some(now);
        }
        Ok(out)
    }

    /// Handle up to `max_messages_per_pump` received messages; payloads and
    /// snapshot requests are collected in `incoming` for after the loop
    /// ([`import`](Self::import), [`send_snapshot`](Self::send_snapshot)).
    /// Stops at the first transport error, keeping what was collected before it
    /// (both are still handled).
    fn receive(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
        incoming: &mut Incoming,
        now: Instant,
        out: &mut PumpOutcome,
    ) -> Result<(), SyncError> {
        for _ in 0..self.config.max_messages_per_pump {
            let Some(msg) = transport.recv()? else {
                break;
            };
            out.received += 1;
            self.stats.messages_received += 1;
            self.handle(docs, msg, incoming, now, out);
        }
        Ok(())
    }

    fn maybe_hello(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
        now: Instant,
        out: &mut PumpOutcome,
    ) -> Result<(), SyncError> {
        let keys = self.offered(docs);
        let due = match (self.last_hello, self.config.hello_interval) {
            (None, _) => true,
            (Some(t), Some(every)) => now.saturating_duration_since(t) >= every,
            (Some(_), None) => false,
        };
        let new_doc = keys.iter().any(|k| !self.announced.contains(k));
        if !due && !new_doc {
            return Ok(());
        }
        let versions: Vec<(DocKey, VersionVector)> = keys
            .iter()
            .filter_map(|k| Some((k.clone(), docs.version(k)?)))
            .collect();
        self.announced = keys.into_iter().collect();
        self.last_hello = Some(now);
        self.hello_seq += 1;
        let hello = Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: self.config.client.clone(),
            versions,
            seq: self.hello_seq,
            // `versions` include what the remote sent before that `Hello`: a
            // pump imports what it received before it says hello again (what
            // could not be imported is missing, and the remote sees that).
            // What arrived and still waits for its import is not in them.
            ack: Some(self.imported_hello_seq),
        };
        self.send(transport, hello, out)
    }

    /// Tell the transport to forget the retired documents this link
    /// carried (a shared folder's logs of a deleted branch), once per link.
    fn forget_retired(&mut self, docs: &dyn DocSet, transport: &mut dyn Transport) {
        let retired: Vec<DocKey> = self
            .link_docs
            .iter()
            .filter(|doc| !self.forgotten.contains(*doc) && docs.retired(doc))
            .cloned()
            .collect();
        for doc in retired {
            transport.forget(&doc);
            self.forgotten.insert(doc);
        }
    }

    fn handle(
        &mut self,
        docs: &dyn DocSet,
        msg: Message,
        incoming: &mut Incoming,
        now: Instant,
        out: &mut PumpOutcome,
    ) {
        match msg {
            Message::Hello {
                protocol,
                client,
                versions,
                seq,
                ack,
            } => {
                self.remote_protocol = Some(protocol);
                self.remote_client = Some(client);
                self.remote_hello_seq = self.remote_hello_seq.max(seq);
                self.link_docs
                    .extend(versions.iter().map(|(key, _)| key.clone()));
                for (key, _) in &versions {
                    if docs.version(key).is_none()
                        && !docs.retired(key)
                        && !out.unknown_docs.contains(key)
                    {
                        out.unknown_docs.push(key.clone());
                    }
                }
                // Replace, not merge: if the remote lost something (a message
                // dropped on the way) we must send it again. Except what we sent
                // after the `Hello` of ours it acknowledges, as long as what we
                // sent before it arrived: that may still be on its way (a large
                // transfer over a slow link outlasts the hello interval), and
                // sending it again would only pile up copies.
                let versions: BTreeMap<DocKey, VersionVector> = versions.into_iter().collect();
                let listed_before = self.confirmed.replace(versions.clone());
                let mut remote = versions;
                match ack.filter(|_| self.config.hello_interval.is_some()) {
                    Some(ack) => self
                        .in_flight
                        .on_hello(ack, listed_before.as_ref(), &mut remote),
                    None => self.in_flight.clear(),
                }
                self.remote = Some(remote);
            }
            Message::Updates { doc, version, data } | Message::Snapshot { doc, version, data } => {
                self.stats.bytes_received += data.len() as u64;
                if !self.link_docs.contains(&doc) {
                    self.link_docs.insert(doc.clone());
                }
                if let Some(remote) = &mut self.remote {
                    remote.entry(doc.clone()).or_default().merge(&version);
                }
                if let Some(confirmed) = &mut self.confirmed {
                    confirmed.entry(doc.clone()).or_default().merge(&version);
                }
                // Imported after the receive loop.
                self.arrived.push_back(Arrived {
                    doc,
                    version,
                    data: UpdateParts::new(data),
                });
            }
            Message::Presence { ref client, .. } => {
                if client != &self.config.client {
                    out.presence_changed |= self.peers.apply(&msg, now).unwrap_or(false);
                    out.presence_received.push(msg);
                }
            }
            Message::SnapshotRequest { doc } => {
                if !incoming.snapshot_requests.contains(&doc) {
                    incoming.snapshot_requests.push(doc);
                }
            }
        }
    }

    /// Answer a `SnapshotRequest` (after this pump's import): a snapshot of the
    /// whole document. Documents we do not have are not answered, nor is
    /// anything without `send_data`.
    ///
    /// The document's ops the remote is not known to have go out first, as
    /// an update ([`send_missing`](Self::send_missing) would send them
    /// later, held back by `min_send_interval`), so the snapshot holds
    /// nothing that was not sent otherwise. A shared folder may not write
    /// the snapshot (larger than a log record, spec 4.3) and keeps its log
    /// as it is; counting edits that only the snapshot carried as sent
    /// would leave the log a gap that no session sends again. Neither waits
    /// for flow control (`max_backlog`): on a held-back link the update is
    /// mostly what flow control held back, so one answer can leave two
    /// messages more waiting (a hub that answers a slow client's requests can
    /// reach its `max_unsent` and drop it; BAE clients send none over a hub).
    ///
    /// A snapshot that does not fit in one message
    /// ([`SyncError::MessageTooLarge`]) is reported in `out.errors` and not
    /// counted as sent. A snapshot holds the whole history plus the current
    /// state, so it seldom gets smaller (only when removed or overwritten
    /// values free more state than the ops since added): later requests for
    /// that document are not answered (not exported again on every request)
    /// until a link takes larger messages, or until the document is
    /// replaced under the same key. BAE's own snapshot requests come from
    /// shared folders (compaction, takeover, repair: spec 4.3); BAE clients
    /// do not send them over a hub link, but the protocol allows it and the
    /// relay answers them like any other.
    ///
    /// A link with a thread of its own exports the snapshot there
    /// ([`Transport::send_snapshot_of`]). Only the update before it then counts
    /// as sent: whether the snapshot can be exported is not known yet.
    fn send_snapshot(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
        doc: DocKey,
        out: &mut PumpOutcome,
    ) -> Result<(), SyncError> {
        if !self.config.send_data || self.snapshot_too_large(docs, &doc) {
            return Ok(());
        }
        let Some(version) = docs.version(&doc) else {
            return Ok(());
        };
        if let Some(mut remote) = self.remote.take() {
            let known = remote.entry(doc.clone()).or_default();
            let sent = if known.includes_vv(&version) || self.may_not_fit(&doc, &version, known) {
                None
            } else {
                self.send_updates(docs, transport, &doc, &version, known, out)
            };
            self.remote = Some(remote);
            if let Some(Err(e)) = sent {
                return Err(e);
            }
        }
        if let Some(source) = docs.document(&doc)
            && transport.send_snapshot_of(&doc, &source)
        {
            self.stats.messages_sent += 1;
            out.sent += 1;
            return Ok(());
        }
        let data = match docs.export_snapshot(&doc) {
            Ok(data) => {
                self.snapshot_unexportable.remove(&doc);
                data
            }
            Err(e) => {
                self.snapshot_unexportable.insert(doc, version);
                out.errors.push(e);
                return Ok(());
            }
        };
        let msg = Message::Snapshot {
            doc: doc.clone(),
            version: version.clone(),
            data,
        };
        match self.send(transport, msg, out) {
            Err(SyncError::MessageTooLarge { doc: of, size, max }) => {
                self.snapshot_too_large.insert(doc, (version, max));
                out.errors
                    .push(SyncError::MessageTooLarge { doc: of, size, max });
                Ok(())
            }
            // Counted as sent even when the send failed otherwise, as in
            // `send_missing`.
            r => {
                self.snapshot_too_large.remove(&doc);
                if let Some(remote) = &mut self.remote {
                    remote.entry(doc.clone()).or_default().merge(&version);
                    if self.config.hello_interval.is_some() {
                        self.in_flight.sent(&doc, self.hello_seq, &version);
                    }
                }
                r
            }
        }
    }

    /// Send our presence when it changed or the heartbeat is due, or "left".
    ///
    /// A presence that does not fit in one message on the link
    /// ([`SyncError::MessageTooLarge`]: its selection or `editing` lists are
    /// very long and the link takes little, e.g. a hub's read-only limit) is
    /// skipped like a document: reported once in `out.errors`, not sent again
    /// until it changes, and the link goes on. Others see our last presence
    /// that fitted until it expires (`presence_ttl`). Failing the pump
    /// instead would drop the link and send the same presence after every
    /// reconnect, so a viewer selecting many layers would go offline for
    /// good.
    fn maybe_presence(
        &mut self,
        transport: &mut dyn Transport,
        now: Instant,
        out: &mut PumpOutcome,
    ) -> Result<(), SyncError> {
        let state = if self.presence_leave {
            None
        } else if let Some(p) = &self.presence {
            let due = self.presence_dirty
                || (!self.presence_too_large
                    && self.last_presence.is_none_or(|t| {
                        now.saturating_duration_since(t) >= self.config.presence_heartbeat
                    }));
            if !due {
                return Ok(());
            }
            Some(serde_json::to_vec(p).expect("presence serializes"))
        } else {
            return Ok(());
        };
        // A desktop folder may publish a motion-free heartbeat immediately
        // before this sample. Leave room for both in the same sequence.
        self.presence_seq += 2;
        let msg = Message::Presence {
            client: self.config.client.clone(),
            seq: self.presence_seq,
            ttl_ms: u32::try_from(self.config.presence_ttl.as_millis()).unwrap_or(u32::MAX),
            state,
        };
        match self.send(transport, msg, out) {
            Ok(()) => self.presence_too_large = false,
            // "Left" carries no state and always fits.
            Err(e @ SyncError::MessageTooLarge { .. }) if !self.presence_leave => {
                if !self.presence_too_large {
                    self.presence_too_large = true;
                    out.errors.push(e);
                }
            }
            Err(e) => return Err(e),
        }
        self.presence_dirty = false;
        self.presence_leave = false;
        self.last_presence = Some(now);
        Ok(())
    }

    /// Import what arrived, one batch per document (one mirror update and one
    /// event per sublayer instead of one per message); with a `budget`, what
    /// can be imported in about that time.
    fn import(&mut self, docs: &mut dyn DocSet, budget: Option<Duration>, out: &mut PumpOutcome) {
        let started = Instant::now();
        loop {
            let next = match budget {
                Some(_) => self.arrived.front().map(|a| &a.doc),
                None => self.arrived.iter().map(|a| &a.doc).min(),
            };
            let Some(doc) = next.cloned() else {
                self.imported_hello_seq = self.remote_hello_seq;
                self.import_rate = self.import_rate.min(START_RATE);
                return;
            };
            // A deleted branch's: neither imported nor unknown (spec 5.7).
            let retired = docs.retired(&doc);
            // A set may create documents on import (the relay does), so a missing
            // document is only "unknown" if the set says so.
            let have = docs.version(&doc).unwrap_or_default();
            // What is left of the budget: at least half of it.
            let left = budget.map(|budget| budget.saturating_sub(started.elapsed()));
            let aimed = left.map(|left| import_step(left, self.import_rate));
            let step = aimed.map(|(step, _)| step);
            let mut taken = 0;
            let mut batch: Vec<(VersionVector, Vec<u8>)> = Vec::new();
            let mut whole = 0;
            for a in self.arrived.iter_mut().filter(|a| a.doc == doc) {
                if retired || have.includes_vv(&a.version) {
                    a.data = UpdateParts::new(Vec::new());
                    self.stats.redundant += 1;
                    continue;
                }
                let part = match step {
                    Some(step) => {
                        let (part, ops) = a.data.take(step - taken);
                        taken = (taken + ops).min(step);
                        part
                    }
                    None => a.data.take_rest(),
                };
                batch.push((a.version.clone(), part));
                if a.data.left() > 0 {
                    break;
                }
                whole += 1;
                if step == Some(taken) {
                    break;
                }
            }
            self.arrived.retain(|a| a.doc != doc || a.data.left() > 0);
            if batch.is_empty() {
                continue;
            }
            let began = Instant::now();
            match docs.import_batch(&doc, &batch) {
                Ok(Imported::Done(event)) => {
                    self.stats.imports += whole;
                    if let Some(ev) = event.filter(|e| !e.is_empty()) {
                        out.events.push(ev);
                    }
                }
                // Dropped: our `Hello`s do not show it, so the remote sends it
                // again (a document we do not have: at once when our `Hello`
                // first lists it).
                Ok(Imported::UnknownDoc) => {
                    if !out.unknown_docs.contains(&doc) {
                        out.unknown_docs.push(doc);
                    }
                }
                Err(e) => out.errors.push(e),
            }
            if let (Some(budget), Some(aimed)) = (budget, aimed) {
                let took = began.elapsed().as_secs_f64();
                self.import_rate = next_rate(self.import_rate, aimed, taken, took);
                if !self.arrived.is_empty() && started.elapsed() * 2 >= budget {
                    return;
                }
            }
        }
    }

    /// Send every document's ops the remote is not known to have. Returns whether
    /// anything was sent. A failed send does not stop the others: they are
    /// already counted as sent, and a transport can fail one message and take
    /// the next (a shared folder whose log for one document cannot be
    /// written). The first error is returned.
    ///
    /// A document whose update does not fit in one message
    /// ([`SyncError::MessageTooLarge`]: nothing was sent, the link is fine) is
    /// only skipped: reported in `out.errors`, not counted as sent (so not
    /// known by the remote, not on its way, and unsynced), and not exported
    /// again until it may have become smaller ([`TooLarge`]). What is
    /// remembered of documents no longer in `docs` (a sublayer removed) is
    /// forgotten here.
    ///
    /// With `flow`, stops before a document while the transport's backlog is
    /// over `max_backlog`; the next call starts with that document. Sends
    /// nothing without `send_data`.
    fn send_missing(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
        flow: bool,
        out: &mut PumpOutcome,
    ) -> Result<bool, SyncError> {
        if !self.config.send_data {
            return Ok(false);
        }
        let Some(mut remote) = self.remote.take() else {
            return Ok(false);
        };
        let max_backlog = self.config.max_backlog.filter(|_| flow);
        let mut keys = self.offered(docs);
        if !self.too_large.is_empty()
            || !self.snapshot_too_large.is_empty()
            || !self.update_unexportable.is_empty()
            || !self.snapshot_unexportable.is_empty()
        {
            // A set: searching `keys` for each memo would cost documents x
            // memos on every pump when many documents do not fit.
            let present: BTreeSet<&DocKey> = keys.iter().collect();
            self.too_large.retain(|k, _| present.contains(k));
            self.snapshot_too_large.retain(|k, _| present.contains(k));
            self.update_unexportable.retain(|k, _| present.contains(k));
            self.snapshot_unexportable
                .retain(|k, _| present.contains(k));
        }
        if let Some(next) = self.next_doc.take()
            && let Some(i) = keys.iter().position(|k| *k == next)
        {
            keys.rotate_left(i);
        }
        let mut sent = false;
        let mut failed = None;
        // Exports that did not fit in one message this pump: under flow
        // control the second one ends the pump, as a full backlog does, so a
        // link that takes little (a peer announcing a tiny limit, a hub with
        // a small `max_message`) does not make one pump export every
        // document it cannot send (#1056).
        let mut wasted = 0;
        for key in keys {
            if max_backlog.is_some() && wasted >= 2 {
                self.next_doc = Some(key);
                self.stats.held_back += 1;
                break;
            }
            let Some(local) = docs.version(&key) else {
                continue;
            };
            let known = remote.entry(key.clone()).or_default();
            if known.includes_vv(&local) {
                self.too_large.remove(&key);
                continue;
            }
            // Did not fit, or could not be exported, and cannot have become
            // smaller since: skipped before flow control, so it never holds
            // up the others.
            if self.may_not_fit(&key, &local, known) {
                continue;
            }
            if let Some(max) = max_backlog
                && transport.backlog() > max
            {
                self.next_doc = Some(key);
                self.stats.held_back += 1;
                break;
            }
            match self.send_updates(docs, transport, &key, &local, known, out) {
                Some(r) => {
                    sent = true;
                    if let Err(e) = r {
                        failed.get_or_insert(e);
                    }
                }
                None if self.too_large.contains_key(&key) => wasted += 1,
                None => {}
            }
        }
        self.remote = Some(remote);
        match failed {
            Some(e) => Err(e),
            None => Ok(sent),
        }
    }

    /// Send `key`'s ops from `known` (what the remote is known to have) to
    /// `local` as one `Updates`, and count them in `known` as sent, also
    /// when the send failed otherwise (the transport may have taken it;
    /// the error is returned). `None`: nothing was sent, because the export
    /// failed or the message does not fit in one message on the link (only
    /// this document is stuck, spec 2.4: remembered in `too_large`). Both
    /// are in `out.errors`.
    fn send_updates(
        &mut self,
        docs: &dyn DocSet,
        transport: &mut dyn Transport,
        key: &DocKey,
        local: &VersionVector,
        known: &mut VersionVector,
        out: &mut PumpOutcome,
    ) -> Option<Result<(), SyncError>> {
        let data = match docs.export_updates(key, known) {
            Ok(data) => {
                self.update_unexportable.remove(key);
                data
            }
            Err(e) => {
                self.update_unexportable
                    .insert(key.clone(), TooLarge::new(local, known));
                out.errors.push(e);
                return None;
            }
        };
        let msg = Message::Updates {
            doc: key.clone(),
            version: local.clone(),
            data,
        };
        match self.send(transport, msg, out) {
            Err(SyncError::MessageTooLarge { doc, size, max }) => {
                self.too_large
                    .insert(key.clone(), (TooLarge::new(local, known), max));
                out.errors
                    .push(SyncError::MessageTooLarge { doc, size, max });
                None
            }
            r => {
                self.too_large.remove(key);
                if !self.link_docs.contains(key) {
                    self.link_docs.insert(key.clone());
                }
                known.merge(local);
                if self.config.hello_interval.is_some() {
                    self.in_flight.sent(key, self.hello_seq, local);
                }
                Some(r)
            }
        }
    }

    /// Hand `msg` to the transport. Its data counts in
    /// [`SyncStats::bytes_sent`] unless the transport refused it as too large.
    fn send(
        &mut self,
        transport: &mut dyn Transport,
        msg: Message,
        out: &mut PumpOutcome,
    ) -> Result<(), SyncError> {
        let data = match &msg {
            Message::Updates { data, .. } | Message::Snapshot { data, .. } => data.len() as u64,
            _ => 0,
        };
        match transport.send(msg) {
            Ok(()) => {
                self.stats.bytes_sent += data;
                self.stats.messages_sent += 1;
                out.sent += 1;
                Ok(())
            }
            Err(e @ SyncError::MessageTooLarge { .. }) => Err(e),
            Err(e) => {
                self.stats.bytes_sent += data;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::docs::MemDocs;

    /// A link whose backlog grows with every message sent and drains only when
    /// the test says so. Refuses messages over `max`, as a hub link does.
    #[derive(Default)]
    struct Lagging {
        inbox: VecDeque<Message>,
        sent: Vec<Message>,
        backlog: usize,
        max: Option<usize>,
        /// Messages refused as too large.
        refused: usize,
    }

    impl Transport for Lagging {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            crate::transport::check_size(&msg, self.max).inspect_err(|_| self.refused += 1)?;
            self.backlog += msg.approx_len();
            self.sent.push(msg);
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(self.inbox.pop_front())
        }

        fn backlog(&self) -> usize {
            self.backlog
        }

        fn max_message_size(&self) -> Option<usize> {
            self.max
        }
    }

    impl Lagging {
        /// Documents of the data messages sent since the last call.
        fn data_sent(&mut self) -> Vec<String> {
            self.sent
                .drain(..)
                .filter_map(|m| match m {
                    Message::Updates { doc, .. } | Message::Snapshot { doc, .. } => {
                        Some(doc.to_string())
                    }
                    _ => None,
                })
                .collect()
        }
    }

    fn key(s: &str) -> DocKey {
        DocKey::parse(s).unwrap()
    }

    /// `n` pseudo-random characters (Loro does not get them much smaller).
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

    fn set(docs: &MemDocs, doc: &str, value: String) {
        let d = docs.get(&key(doc)).unwrap();
        d.get_map("m").insert("v", value).unwrap();
        d.commit();
    }

    /// With a budget, a large update comes in over several pumps. What still
    /// waits is not claimed: our `Hello`s do not acknowledge it, we are not
    /// caught up, and a snapshot asked for after it is sent when it is in.
    /// All of it is in at once when the link fails and before it closes.
    #[test]
    fn the_import_step_follows_the_speed_and_the_budget() {
        let ms = |ms: u64| Duration::from_millis(ms);
        // Most of the time, but at least a block.
        assert_eq!(import_step(ms(2), START_RATE).0, 256);
        assert_eq!(import_step(ms(8), START_RATE).0, 1024);
        assert_eq!(import_step(Duration::ZERO, START_RATE).0, MIN_STEP);
        let step = import_step(ms(2), START_RATE);
        // Half as fast as thought: half. Four times as fast: twice, at first.
        assert_eq!(next_rate(START_RATE, step, 256, 0.0032), 8e4);
        assert_eq!(next_rate(8e4, step, 256, 0.0008), 1.6e5);
        assert_eq!(next_rate(START_RATE, step, 256, 0.0004), 3.2e5);
        // One small edit is no measure, unless it took long. Even then the
        // step is not below the least.
        assert_eq!(next_rate(START_RATE, step, 3, 0.0003), START_RATE);
        let slow = next_rate(START_RATE, step, 3, 0.03);
        assert_eq!(import_step(ms(2), slow).0, MIN_STEP);
    }

    #[test]
    fn a_large_update_is_imported_over_several_pumps() {
        /// A link that drops after its last message.
        struct Dropped(Lagging);
        impl Transport for Dropped {
            fn send(&mut self, msg: Message) -> Result<(), SyncError> {
                self.0.send(msg)
            }
            fn recv(&mut self) -> Result<Option<Message>, SyncError> {
                self.0.recv()?.map(Some).ok_or(SyncError::Closed)
            }
        }
        let peer = ClientId::new("peer").unwrap();
        let theirs = bae_model::loro::LoroDoc::new();
        let base = theirs.export(bae_model::loro::ExportMode::Snapshot);
        let base = base.unwrap();
        for i in 0..3000 {
            let map = theirs.get_map("m");
            map.insert(&format!("{i}"), text(i + 1, 50)).unwrap();
        }
        theirs.commit();
        let version = theirs.oplog_vv();
        let data = theirs.export(bae_model::loro::ExportMode::all_updates());
        let data = bae_model::small_blocks(data.unwrap());
        let start = |budget| {
            let mut docs = MemDocs::new();
            docs.load(key("a"), &base).unwrap();
            let mut config = SessionConfig::new(ClientId::new("me").unwrap());
            config.hello_interval = Some(Duration::ZERO);
            config.import_budget = budget;
            let mut t = Lagging::default();
            t.inbox.extend([
                Message::Hello {
                    protocol: PROTOCOL_VERSION,
                    client: peer.clone(),
                    versions: vec![(key("a"), version.clone())],
                    seq: 1,
                    ack: None,
                },
                Message::Updates {
                    doc: key("a"),
                    version: version.clone(),
                    data: data.clone(),
                },
                Message::SnapshotRequest { doc: key("a") },
            ]);
            (docs, SyncSession::new(config), t)
        };
        let all_in = |docs: &MemDocs, s: &SyncSession| {
            let same = docs.get(&key("a")).unwrap().get_deep_value() == theirs.get_deep_value();
            assert_eq!(same, !s.is_importing());
            assert_eq!(same, s.is_caught_up(docs));
            same
        };
        let acks = |t: &mut Lagging| -> Vec<Option<u64>> {
            let sent = t.sent.drain(..);
            sent.filter_map(|m| match m {
                Message::Hello { ack, .. } => Some(ack),
                _ => None,
            })
            .collect()
        };

        // No time at all: one block at a time.
        let tight = Some(Duration::from_nanos(1));
        let (mut docs, mut s, mut t) = start(tight);
        let mut pumps = 0;
        loop {
            s.pump(&mut docs, &mut t).unwrap();
            pumps += 1;
            if all_in(&docs, &s) {
                break;
            }
            assert_eq!(s.pending_snapshot_requests(), 1);
            assert!(acks(&mut t).iter().all(|ack| *ack == Some(0)));
        }
        assert!(pumps > 10, "{pumps}");
        // However fast these were: what comes next may be slower to take in.
        assert!(s.import_rate <= START_RATE, "{}", s.import_rate);
        assert_eq!(s.stats().imports, 1);
        let snapshots = t.sent.iter().filter_map(|m| match m {
            Message::Snapshot { version, .. } => Some(version),
            _ => None,
        });
        assert!(snapshots.eq([&version]));
        t.sent.clear();
        s.pump(&mut docs, &mut t).unwrap();
        assert!(acks(&mut t).contains(&Some(1)));

        // As before without a budget, or with time enough.
        for budget in [None, Some(Duration::from_secs(60))] {
            let (mut docs, mut s, mut t) = start(budget);
            s.pump(&mut docs, &mut t).unwrap();
            assert!(all_in(&docs, &s));
        }

        let (mut docs, mut s, t) = start(tight);
        assert!(s.pump(&mut docs, &mut Dropped(t)).is_err());
        assert!(all_in(&docs, &s));

        let (mut docs, mut s, mut t) = start(tight);
        s.pump(&mut docs, &mut t).unwrap();
        assert!(!all_in(&docs, &s));
        s.finish_import(&mut docs);
        assert!(all_in(&docs, &s));
    }

    /// One import, one event for whoever listens to the document.
    #[test]
    fn all_updates_of_a_document_are_one_import_without_a_budget() {
        let mut docs = Synthetic::new(1, 0);
        let mut t = Lagging::default();
        for i in 1..=3 {
            let mut version = VersionVector::new();
            version.insert(100, i);
            t.inbox.push_back(Message::Updates {
                doc: key("layer00000"),
                version,
                data: vec![0; 100],
            });
        }
        let mut s = SyncSession::new(SessionConfig::new(ClientId::new("me").unwrap()));
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(docs.imports, [3]);
    }

    #[test]
    fn document_data_waits_while_the_transport_lags() {
        let mut docs = MemDocs::new();
        for (i, doc) in ["a", "b", "c"].into_iter().enumerate() {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m")
                .insert("v", text(i as u64 + 1, 4000))
                .unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        let mut config = SessionConfig::new(ClientId::new("relay").unwrap());
        config.hello_interval = None;
        config.max_backlog = Some(1000);
        let mut s = SyncSession::new(config);
        s.set_presence(PresenceState::default());
        let peer = ClientId::new("peer").unwrap();
        // The peer has nothing, and says so twice (the second time while the
        // first message is still on its way).
        let mut t = Lagging::default();
        t.inbox.push_back(Message::hello(peer.clone(), Vec::new()));
        let pump = |s: &mut SyncSession, docs: &mut MemDocs, t: &mut Lagging| {
            s.pump(docs, t).unwrap();
            t.data_sent()
        };

        // One document goes out, however large (over `max_backlog` on its
        // own), then the rest waits.
        assert_eq!(pump(&mut s, &mut docs, &mut t), ["a"]);
        assert!(t.backlog > 4000);
        assert_eq!(s.stats().held_back, 1);
        // Waiting: the stale `Hello` is taken in, presence still goes out, no
        // document data does.
        t.inbox.push_back(Message::hello(peer.clone(), Vec::new()));
        s.set_presence(PresenceState {
            name: "relay".into(),
            ..PresenceState::default()
        });
        s.pump(&mut docs, &mut t).unwrap();
        assert!(t.inbox.is_empty());
        assert!(
            t.sent.iter().any(|m| matches!(m, Message::Presence { .. })),
            "{:?}",
            t.sent
        );
        assert!(t.data_sent().is_empty());
        assert_eq!(s.unsynced(&docs).len(), 3);
        // Each time the backlog drained, the next document: the one it stopped
        // at first. The stale `Hello` costs one more copy of `a`, not one per
        // `Hello`.
        for want in ["b", "c", "a"] {
            t.backlog = 0;
            assert_eq!(pump(&mut s, &mut docs, &mut t), [want]);
        }
        t.backlog = 0;
        assert!(pump(&mut s, &mut docs, &mut t).is_empty());
        assert!(s.unsynced(&docs).is_empty());

        // `flush` does not wait.
        set(&docs, "b", "edit".into());
        t.backlog = 1 << 20;
        s.pump(&mut docs, &mut t).unwrap();
        assert!(t.data_sent().is_empty());
        s.flush(&docs, &mut t).unwrap();
        assert_eq!(t.data_sent(), ["b"]);
        // Without flow control, nothing waits.
        set(&docs, "c", "edit".into());
        s.config_mut().max_backlog = None;
        assert_eq!(pump(&mut s, &mut docs, &mut t), ["c"]);
    }

    /// A burst of snapshot requests (a shared folder after a NAS hiccup) is
    /// answered a few per pump, oldest first: none is dropped, a repeated one
    /// is answered once, and `reset` drops what the old link asked for.
    #[test]
    fn snapshot_requests_are_answered_a_few_per_pump() {
        let mut docs = MemDocs::new();
        let names = ["a", "b", "c", "d", "e"];
        for (i, doc) in names.into_iter().enumerate() {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m").insert("v", text(i as u64 + 1, 50)).unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        let mut s = SyncSession::new(SessionConfig::new(ClientId::new("me").unwrap()));
        let mut t = Lagging::default();
        let folder = ClientId::new("shared-folder").unwrap();
        let all: Vec<_> = names
            .iter()
            .map(|n| (key(n), docs.version(&key(n)).unwrap()))
            .collect();
        t.inbox
            .push_back(Message::hello(folder.clone(), all.clone()));
        for doc in names.into_iter().chain(["b"]) {
            t.inbox
                .push_back(Message::SnapshotRequest { doc: key(doc) });
        }
        let snapshots = |t: &mut Lagging| -> Vec<String> {
            t.sent
                .drain(..)
                .filter_map(|m| match m {
                    Message::Snapshot { doc, .. } => Some(doc.to_string()),
                    _ => None,
                })
                .collect()
        };
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots(&mut t), ["a", "b"]);
        assert_eq!(s.pending_snapshot_requests(), 3);
        // A request for one that still waits is not queued twice.
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("d") });
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots(&mut t), ["c", "d"]);
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots(&mut t), ["e"]);
        assert_eq!(s.pending_snapshot_requests(), 0);
        s.pump(&mut docs, &mut t).unwrap();
        assert!(snapshots(&mut t).is_empty());

        // More per pump when configured; zero still answers one.
        s.config_mut().max_snapshots_per_pump = 0;
        for doc in ["a", "b"] {
            t.inbox
                .push_back(Message::SnapshotRequest { doc: key(doc) });
        }
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots(&mut t), ["a"]);
        s.config_mut().max_snapshots_per_pump = 10;
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots(&mut t), ["b"]);

        // The requests of a link that is gone are not answered on the next.
        s.config_mut().max_snapshots_per_pump = 1;
        for doc in ["c", "d"] {
            t.inbox
                .push_back(Message::SnapshotRequest { doc: key(doc) });
        }
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots(&mut t), ["c"]);
        s.reset();
        assert_eq!(s.pending_snapshot_requests(), 0);
        t.inbox.push_back(Message::hello(folder, all));
        s.pump(&mut docs, &mut t).unwrap();
        assert!(snapshots(&mut t).is_empty());
    }

    /// The documents of the snapshots a [`Lagging`] transport sent (drains
    /// `sent`).
    fn snapshots_sent(t: &mut Lagging) -> Vec<String> {
        t.sent
            .drain(..)
            .filter_map(|m| match m {
                Message::Snapshot { doc, .. } => Some(doc.to_string()),
                _ => None,
            })
            .collect()
    }

    /// Five small documents, `a` to `e`.
    fn five_docs() -> MemDocs {
        let mut docs = MemDocs::new();
        for (i, doc) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m").insert("v", text(i as u64 + 1, 50)).unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        docs
    }

    /// Requests that would not be answered (a document we do not have, or
    /// a link we send no data to) are not kept: a remote (a read-only hub
    /// client may ask for snapshots) cannot grow the queue, nor take the
    /// turns of requests that are answered.
    #[test]
    fn snapshot_requests_that_would_not_be_answered_are_not_kept() {
        let mut docs = five_docs();
        let mut s = SyncSession::new(SessionConfig::new(ClientId::new("me").unwrap()));
        s.config_mut().max_snapshots_per_pump = 1;
        let mut t = Lagging::default();
        t.inbox
            .push_back(Message::hello(ClientId::new("peer").unwrap(), Vec::new()));
        for i in 0..200 {
            t.inbox.push_back(Message::SnapshotRequest {
                doc: key(&format!("missing{i}")),
            });
        }
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(s.pending_snapshot_requests(), 0);
        assert_eq!(snapshots_sent(&mut t), ["a"]);

        // Without `send_data` nothing is answered, so nothing is kept.
        s.config_mut().send_data = false;
        for doc in ["a", "b", "c"] {
            t.inbox
                .push_back(Message::SnapshotRequest { doc: key(doc) });
        }
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(s.pending_snapshot_requests(), 0);
        assert!(snapshots_sent(&mut t).is_empty());
    }

    /// `flush` answers every request still waiting, whatever
    /// `max_snapshots_per_pump`: the link is about to close, and a request
    /// not answered now never is (a shared folder whose write failed keeps
    /// waiting for its repair snapshot).
    #[test]
    fn flush_answers_every_waiting_snapshot_request() {
        let mut docs = five_docs();
        let mut s = SyncSession::new(SessionConfig::new(ClientId::new("me").unwrap()));
        let mut t = Lagging::default();
        t.inbox.push_back(Message::hello(
            ClientId::new("shared-folder").unwrap(),
            Vec::new(),
        ));
        for doc in ["a", "b", "c", "d", "e"] {
            t.inbox
                .push_back(Message::SnapshotRequest { doc: key(doc) });
        }
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(snapshots_sent(&mut t), ["a", "b"]);
        assert_eq!(s.pending_snapshot_requests(), 3);
        s.flush(&docs, &mut t).unwrap();
        assert_eq!(snapshots_sent(&mut t), ["c", "d", "e"]);
        assert_eq!(s.pending_snapshot_requests(), 0);
    }

    /// A snapshot answer goes after the document's ops the remote is not
    /// known to have, sent as an update although `min_send_interval` holds
    /// sends back: a shared folder may not write the snapshot (larger than
    /// a log record, spec 4.3), and edits only the snapshot carried would
    /// then be in no file while the session counts them as sent. Other
    /// documents stay held back.
    #[test]
    fn a_snapshot_answer_goes_after_the_documents_unsent_ops() {
        let mut docs = five_docs();
        let mut config = SessionConfig::new(ClientId::new("me").unwrap());
        config.hello_interval = None;
        config.min_send_interval = Duration::from_secs(60);
        let mut s = SyncSession::new(config);
        let mut t = Lagging::default();
        t.inbox.push_back(Message::hello(
            ClientId::new("shared-folder").unwrap(),
            Vec::new(),
        ));
        let start = Instant::now();
        s.pump_at(&mut docs, &mut t, start).unwrap();
        assert_eq!(t.data_sent().len(), 5);
        set(&docs, "a", text(10, 20));
        set(&docs, "b", text(11, 20));
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        s.pump_at(&mut docs, &mut t, start + Duration::from_secs(1))
            .unwrap();
        let sent: Vec<(String, bool)> = t
            .sent
            .drain(..)
            .filter_map(|m| match m {
                Message::Updates { doc, .. } => Some((doc.to_string(), false)),
                Message::Snapshot { doc, .. } => Some((doc.to_string(), true)),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [("a".into(), false), ("a".into(), true)]);
        assert_eq!(s.unsynced(&docs), [key("b")]);
    }

    /// The update sent before a snapshot answer fails (not for its size):
    /// the error is returned, as for any send, and that document's snapshot
    /// is not sent after it (the link failed; the snapshot would claim the
    /// update arrived). Its ops count as sent, as in `send_missing`. The
    /// next waiting request is still answered.
    #[test]
    fn a_failed_update_before_a_snapshot_answer_is_returned_without_the_snapshot() {
        /// Fails every update once `fail` is set; takes everything else.
        #[derive(Default)]
        struct FailsUpdates {
            inbox: VecDeque<Message>,
            sent: Vec<(String, &'static str)>,
            fail: bool,
        }

        impl Transport for FailsUpdates {
            fn send(&mut self, msg: Message) -> Result<(), SyncError> {
                match &msg {
                    Message::Updates { doc, .. } => {
                        if self.fail {
                            return Err(SyncError::Closed);
                        }
                        self.sent.push((doc.to_string(), "update"));
                    }
                    Message::Snapshot { doc, .. } => self.sent.push((doc.to_string(), "snapshot")),
                    _ => {}
                }
                Ok(())
            }

            fn recv(&mut self) -> Result<Option<Message>, SyncError> {
                Ok(self.inbox.pop_front())
            }
        }

        let mut docs = five_docs();
        let mut config = SessionConfig::new(ClientId::new("me").unwrap());
        config.hello_interval = None;
        config.min_send_interval = Duration::from_secs(60);
        let mut s = SyncSession::new(config);
        let mut t = FailsUpdates::default();
        t.inbox.push_back(Message::hello(
            ClientId::new("shared-folder").unwrap(),
            Vec::new(),
        ));
        let start = Instant::now();
        s.pump_at(&mut docs, &mut t, start).unwrap();
        assert_eq!(t.sent.len(), 5);
        t.sent.clear();
        set(&docs, "a", text(10, 20));
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("b") });
        t.fail = true;
        let r = s.pump_at(&mut docs, &mut t, start + Duration::from_secs(1));
        assert!(matches!(r, Err(SyncError::Closed)), "{r:?}");
        assert_eq!(t.sent, [("b".to_owned(), "snapshot")]);
        assert!(s.unsynced(&docs).is_empty());
        assert_eq!(s.pending_snapshot_requests(), 0);
    }

    /// A session on a link that may not write (a read-only hub token) sends no
    /// document data at all: not what the remote lacks, not snapshot answers,
    /// not on `flush`. It still says hello, publishes presence and receives.
    #[test]
    fn a_session_without_send_data_only_receives() {
        let mut docs = MemDocs::new();
        for doc in ["a", "b"] {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m").insert("v", text(7, 100)).unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        let mut config = SessionConfig::new(ClientId::new("viewer").unwrap());
        config.send_data = false;
        let mut s = SyncSession::new(config);
        s.set_presence(PresenceState::default());
        let hub = ClientId::new("hub").unwrap();
        let mut t = Lagging::default();
        t.inbox.push_back(Message::hello(hub.clone(), Vec::new()));
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        // What the hub has: `b` with an edit we lack.
        let theirs = bae_model::loro::LoroDoc::new();
        theirs
            .import(&docs.export_snapshot(&key("b")).unwrap())
            .unwrap();
        theirs.get_map("m").insert("w", "theirs").unwrap();
        theirs.commit();
        t.inbox.push_back(Message::Updates {
            doc: key("b"),
            version: theirs.oplog_vv(),
            data: theirs
                .export(bae_model::loro::ExportMode::updates(
                    &docs.version(&key("b")).unwrap(),
                ))
                .unwrap(),
        });
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(out.received, 3);
        assert_eq!(docs.version(&key("b")).unwrap(), theirs.oplog_vv());
        set(&docs, "a", "local".into());
        s.pump(&mut docs, &mut t).unwrap();
        s.flush(&docs, &mut t).unwrap();
        let kinds: Vec<_> = t
            .sent
            .iter()
            .map(|m| match m {
                Message::Hello { .. } => "hello",
                Message::Presence { .. } => "presence",
                _ => "data",
            })
            .collect();
        assert!(
            kinds.contains(&"hello") && kinds.contains(&"presence"),
            "{kinds:?}"
        );
        assert!(!kinds.contains(&"data"), "{kinds:?}");
        assert_eq!(s.stats().bytes_sent, 0);
        assert_eq!(s.unsynced(&docs), [key("a")]);
        // Nothing sent, nothing on its way: the hub's next `Hello`, which
        // acknowledges ours, still leaves the edit unsynced.
        assert!(s.in_flight.0.is_empty());
        let seq = s.hello_seq;
        t.inbox.push_back(Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: hub,
            versions: vec![(key("b"), theirs.oplog_vv())],
            seq: 2,
            ack: Some(seq),
        });
        s.pump(&mut docs, &mut t).unwrap();
        assert!(s.in_flight.0.is_empty());
        assert_eq!(s.unsynced(&docs), [key("a")]);
    }

    /// Flow control and the in-flight records (`Hello` `seq`/`ack`) work
    /// together: a document held back for the backlog was not handed to the
    /// transport, so it is not on its way. The remote's `Hello` that
    /// acknowledges ours and lacks it leaves it to be sent once the backlog
    /// drained, and unsynced until then (were it recorded as in flight, it
    /// would count as sent for good and never go out).
    #[test]
    fn documents_held_back_are_not_on_their_way() {
        let mut docs = MemDocs::new();
        for (i, doc) in ["a", "b", "c"].into_iter().enumerate() {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m")
                .insert("v", text(i as u64 + 11, 4000))
                .unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        let mut config = SessionConfig::new(ClientId::new("app").unwrap());
        // Our `Hello`s are numbered and acknowledged (a hub link); only the
        // first goes out here.
        config.hello_interval = Some(Duration::from_secs(3600));
        config.max_backlog = Some(1000);
        let mut s = SyncSession::new(config);
        let hub = ClientId::new("hub").unwrap();
        let hello = |seq, ack| Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: hub.clone(),
            versions: Vec::new(),
            seq,
            ack,
        };
        let mut t = Lagging::default();
        // The hub has nothing (its first `Hello`, before it saw ours).
        t.inbox.push_back(hello(1, None));
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(t.data_sent(), ["a"]);
        let in_flight = |s: &SyncSession| {
            s.in_flight
                .0
                .keys()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(in_flight(&s), ["a"]);
        assert_eq!(s.unsynced(&docs), [key("b"), key("c")]);
        // The hub acknowledges our `Hello` and still lists nothing: `a` may
        // be on its way, `b` and `c` were never sent.
        t.inbox.push_back(hello(2, Some(s.hello_seq)));
        s.pump(&mut docs, &mut t).unwrap();
        assert!(t.data_sent().is_empty(), "the backlog holds them back");
        assert_eq!(in_flight(&s), ["a"]);
        assert_eq!(s.unsynced(&docs), [key("b"), key("c")]);
        for want in ["b", "c"] {
            t.backlog = 0;
            s.pump(&mut docs, &mut t).unwrap();
            assert_eq!(t.data_sent(), [want]);
        }
        assert_eq!(in_flight(&s), ["a", "b", "c"]);
        assert!(s.unsynced(&docs).is_empty());
    }

    /// A link that takes little (a peer that announced a tiny limit, a hub
    /// with a small `max_message`) and reads nothing: one pump exports at
    /// most two documents that do not fit, as flow control holds back the
    /// rest, instead of exporting every one of them at once; later pumps
    /// get to the others (#1056).
    #[test]
    fn exports_that_do_not_fit_count_against_flow_control() {
        let mut docs = MemDocs::new();
        let names: Vec<String> = (0..20).map(|i| format!("d{i:02}")).collect();
        for (i, doc) in names.iter().enumerate() {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m")
                .insert("v", text(i as u64 + 1, 8000))
                .unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        let mut config = SessionConfig::new(ClientId::new("hub").unwrap());
        config.hello_interval = Some(Duration::from_secs(3600));
        config.max_backlog = Some(1 << 20);
        let mut s = SyncSession::new(config);
        let mut t = Lagging {
            max: Some(4096),
            ..Lagging::default()
        };
        t.inbox.push_back(Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: ClientId::new("peer").unwrap(),
            versions: Vec::new(),
            seq: 1,
            ack: None,
        });
        let too_large = |out: &PumpOutcome| {
            out.errors
                .iter()
                .filter(|e| matches!(e, SyncError::MessageTooLarge { doc: Some(_), .. }))
                .count()
        };
        let mut reported = 0;
        for pump in 0..10 {
            let out = s.pump(&mut docs, &mut t).unwrap();
            let n = too_large(&out);
            assert!(n <= 2, "pump {pump} exported {n} that do not fit");
            reported += n;
        }
        assert_eq!(reported, 20);
        assert_eq!(s.too_large(&docs).len(), 20);
        assert!(t.data_sent().is_empty());
    }

    /// A document whose update does not fit in one message is skipped, not
    /// sent: not on its way, not known by the remote, unsynced and listed by
    /// `too_large`, reported once. It does not hold up the others (flow
    /// control goes on with the next document, the rotation still reaches
    /// every one), and neither a later pump, the remote's `Hello`s nor
    /// `flush` export it again. A snapshot answer that does not fit is
    /// reported once and later requests for it are not kept.
    #[test]
    fn a_document_that_does_not_fit_is_skipped_and_reported_once() {
        let mut docs = MemDocs::new();
        for (doc, len) in [("a", 8000), ("b", 600), ("c", 600)] {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m").insert("v", text(len as u64, len)).unwrap();
            d.commit();
            let snapshot = d.export(bae_model::loro::ExportMode::Snapshot).unwrap();
            docs.load(key(doc), &snapshot).unwrap();
        }
        let mut config = SessionConfig::new(ClientId::new("app").unwrap());
        config.hello_interval = Some(Duration::from_secs(3600));
        config.max_backlog = Some(500);
        let mut s = SyncSession::new(config);
        let hub = ClientId::new("hub").unwrap();
        let hello = |seq, ack| Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: hub.clone(),
            versions: Vec::new(),
            seq,
            ack,
        };
        let mut t = Lagging {
            max: Some(4000),
            ..Lagging::default()
        };
        let too_large = |out: &PumpOutcome| {
            out.errors
                .iter()
                .filter(|e| matches!(e, SyncError::MessageTooLarge { .. }))
                .count()
        };
        // `a` does not fit, `b` goes out and fills the backlog, `c` waits.
        t.inbox.push_back(hello(1, None));
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(too_large(&out), 1, "{:?}", out.errors);
        assert!(
            matches!(&out.errors[0], SyncError::MessageTooLarge { doc: Some(d), max: 4000, .. } if *d == key("a")),
            "{:?}",
            out.errors
        );
        assert_eq!(t.data_sent(), ["b"]);
        assert_eq!(s.stats().held_back, 1);
        let in_flight = |s: &SyncSession| {
            s.in_flight
                .0
                .keys()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(in_flight(&s), ["b"]);
        assert_eq!(s.unsynced(&docs), [key("a"), key("c")]);
        assert_eq!(s.too_large(&docs), [key("a")]);
        // The backlog drained: `c`, then nothing. `a` is not tried again,
        // also not after the hub's `Hello` that acknowledges ours and lists
        // nothing (it was never on its way), nor by `flush`.
        for round in 0..3 {
            t.backlog = 0;
            if round == 1 {
                t.inbox.push_back(hello(2, Some(s.hello_seq)));
            }
            let out = s.pump(&mut docs, &mut t).unwrap();
            assert_eq!(too_large(&out), 0, "{:?}", out.errors);
            let want: &[&str] = if round == 0 { &["c"] } else { &[] };
            assert_eq!(t.data_sent(), want);
        }
        let out = s.flush(&docs, &mut t).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert!(t.data_sent().is_empty());
        assert_eq!(in_flight(&s), ["b", "c"]);
        assert_eq!(s.unsynced(&docs), [key("a")]);
        assert_eq!(s.too_large(&docs), [key("a")]);
        // A local edit only makes the update larger: not tried again.
        set(&docs, "a", "more".into());
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(too_large(&out), 0);
        assert!(t.data_sent().is_empty());

        // A snapshot answer that does not fit: reported once, not counted as
        // sent, and later requests for it are not kept.
        let bytes = s.stats().bytes_sent;
        let mut reported = 0;
        for _ in 0..3 {
            t.inbox
                .push_back(Message::SnapshotRequest { doc: key("a") });
            let out = s.pump(&mut docs, &mut t).unwrap();
            reported += too_large(&out);
            assert!(t.data_sent().is_empty());
            assert_eq!(s.pending_snapshot_requests(), 0);
        }
        assert_eq!(reported, 1);
        assert_eq!(s.stats().bytes_sent, bytes);
        assert_eq!(s.unsynced(&docs), [key("a")]);

        // A new link may take more: tried again (once) after `reset`.
        s.reset();
        t.max = Some(1 << 20);
        t.inbox.push_back(hello(3, None));
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert!(t.data_sent().contains(&"a".to_owned()));
        t.backlog = 0;
        for _ in 0..3 {
            s.pump(&mut docs, &mut t).unwrap();
            t.backlog = 0;
        }
        assert!(s.too_large(&docs).is_empty());
        assert!(s.unsynced(&docs).is_empty());
    }

    /// Documents whose key can get a new document: a sublayer deleted and
    /// created again (`Stage::remove_sublayer`, `create_sublayer`).
    #[derive(Default)]
    struct Replaceable(BTreeMap<DocKey, bae_model::loro::LoroDoc>);

    impl Replaceable {
        /// A new document under `doc` (a fresh Loro peer) holding `value`.
        fn put(&mut self, doc: &str, value: String) {
            let d = bae_model::loro::LoroDoc::new();
            d.get_map("m").insert("v", value).unwrap();
            d.commit();
            self.0.insert(key(doc), d);
        }
    }

    impl DocSet for Replaceable {
        fn doc_keys(&self) -> Vec<DocKey> {
            self.0.keys().cloned().collect()
        }

        fn version(&self, doc: &DocKey) -> Option<VersionVector> {
            Some(self.0.get(doc)?.oplog_vv())
        }

        fn export_updates(
            &self,
            doc: &DocKey,
            since: &VersionVector,
        ) -> Result<Vec<u8>, SyncError> {
            Ok(self.0[doc].export(bae_model::loro::ExportMode::updates(since))?)
        }

        fn export_snapshot(&self, doc: &DocKey) -> Result<Vec<u8>, SyncError> {
            Ok(self.0[doc].export(bae_model::loro::ExportMode::Snapshot)?)
        }

        fn import(&mut self, doc: &DocKey, data: &[u8]) -> Result<Imported, SyncError> {
            match self.0.get(doc) {
                Some(d) => {
                    d.import(data)?;
                    Ok(Imported::Done(None))
                }
                None => Ok(Imported::UnknownDoc),
            }
        }
    }

    /// A document that did not fit is replaced by another under the same key
    /// (the layer deleted and created again, now small): the memo of what
    /// did not fit is about the old one, whose ops the new one does not
    /// hold, so the new one is sent at once, also when the old one was
    /// removed for a pump first. Nor is its snapshot refused.
    #[test]
    fn a_document_replaced_under_the_same_key_is_sent() {
        let mut docs = Replaceable::default();
        docs.put("a", text(1, 8000));
        docs.put("b", text(2, 600));
        let mut config = SessionConfig::new(ClientId::new("app").unwrap());
        config.hello_interval = Some(Duration::from_secs(3600));
        config.max_backlog = None;
        let mut s = SyncSession::new(config);
        let mut t = Lagging {
            max: Some(4000),
            ..Lagging::default()
        };
        let too_large = |out: &PumpOutcome| {
            out.errors
                .iter()
                .filter(|e| matches!(e, SyncError::MessageTooLarge { .. }))
                .count()
        };
        t.inbox.push_back(Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: ClientId::new("hub").unwrap(),
            versions: Vec::new(),
            seq: 1,
            ack: None,
        });
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(too_large(&out), 1, "{:?}", out.errors);
        assert_eq!(t.data_sent(), ["b"]);
        assert_eq!(s.too_large(&docs), [key("a")]);
        // Its snapshot does not fit either.
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(too_large(&out), 1, "{:?}", out.errors);
        assert!(t.data_sent().is_empty());

        // Replaced between two pumps: no longer listed as too large, sent on
        // the next pump, and its snapshot is answered.
        docs.put("a", "new layer".into());
        assert!(s.too_large(&docs).is_empty());
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(t.data_sent(), ["a"]);
        assert!(s.unsynced(&docs).is_empty());
        assert!(s.too_large(&docs).is_empty());
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(snapshots_sent(&mut t), ["a"]);
        // The answer that went out drops the old document's snapshot memo.
        assert!(!s.snapshot_too_large.contains_key(&key("a")));

        // Too large again; removed for a pump, then a small one under the
        // same key.
        docs.put("a", text(3, 8000));
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(too_large(&out), 1, "{:?}", out.errors);
        t.inbox
            .push_back(Message::SnapshotRequest { doc: key("a") });
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(too_large(&out), 1, "{:?}", out.errors);
        assert!(t.data_sent().is_empty());
        docs.0.remove(&key("a"));
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        // Forgotten with the document.
        assert!(s.too_large.is_empty() && s.snapshot_too_large.is_empty());
        docs.put("a", "newer layer".into());
        let out = s.pump(&mut docs, &mut t).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(t.data_sent(), ["a"]);
        assert!(s.unsynced(&docs).is_empty());
    }

    /// `n` documents without Loro, each with an update of `size` bytes and
    /// one peer of its own, so a pump does little but the session's own
    /// bookkeeping.
    struct Synthetic {
        versions: BTreeMap<DocKey, VersionVector>,
        size: usize,
        /// How many updates each import had.
        imports: Vec<usize>,
    }

    impl Synthetic {
        fn new(n: usize, size: usize) -> Self {
            let versions = (0..n)
                .map(|i| {
                    let mut vv = VersionVector::new();
                    vv.insert(i as PeerID + 1, 1);
                    (key(&format!("layer{i:05}")), vv)
                })
                .collect();
            Synthetic {
                versions,
                size,
                imports: Vec::new(),
            }
        }
    }

    impl DocSet for Synthetic {
        fn doc_keys(&self) -> Vec<DocKey> {
            self.versions.keys().cloned().collect()
        }

        fn version(&self, doc: &DocKey) -> Option<VersionVector> {
            self.versions.get(doc).cloned()
        }

        fn export_updates(&self, _: &DocKey, _: &VersionVector) -> Result<Vec<u8>, SyncError> {
            Ok(vec![0; self.size])
        }

        fn export_snapshot(&self, _: &DocKey) -> Result<Vec<u8>, SyncError> {
            Ok(vec![0; self.size])
        }

        fn import(&mut self, _: &DocKey, _: &[u8]) -> Result<Imported, SyncError> {
            unreachable!("in batches")
        }

        fn import_batch(
            &mut self,
            _: &DocKey,
            updates: &[(VersionVector, Vec<u8>)],
        ) -> Result<Imported, SyncError> {
            self.imports.push(updates.len());
            Ok(Imported::Done(None))
        }
    }

    /// Refuses document data over `max` bytes (a hub link's limit) and takes
    /// everything else, however large (a `Hello` listing every document).
    struct DataLimited {
        inbox: VecDeque<Message>,
        max: usize,
    }

    impl Transport for DataLimited {
        fn send(&mut self, msg: Message) -> Result<(), SyncError> {
            if matches!(msg, Message::Updates { .. } | Message::Snapshot { .. }) {
                crate::transport::check_size(&msg, Some(self.max))?;
            }
            Ok(())
        }

        fn recv(&mut self) -> Result<Option<Message>, SyncError> {
            Ok(self.inbox.pop_front())
        }
    }

    /// Many documents that do not fit at once (a hub with a small limit and
    /// a newcomer that lacks many large layers): each pump checks what is
    /// remembered of them against the documents, and that stays about
    /// linear in the number of documents. Looked up in the list of
    /// documents one memo at a time, it cost documents x memos per pump on
    /// the thread that owns the stage: 8 times the documents took more than
    /// 50 times as long (about 10 now). Measured as the fastest of a few pumps each, so a
    /// busy machine does not make it fail.
    #[test]
    fn many_documents_that_do_not_fit_do_not_make_pumps_quadratic() {
        let per_pump = |n: usize, runs: usize| {
            let mut docs = Synthetic::new(n, 600);
            let mut config = SessionConfig::new(ClientId::new("app").unwrap());
            config.hello_interval = None;
            // Without flow control the first pump tries every document (with
            // it, two that do not fit end a pump: #1056), so the pumps
            // measured below all look at n memos.
            config.max_backlog = None;
            let mut s = SyncSession::new(config);
            let mut t = DataLimited {
                inbox: VecDeque::new(),
                max: 300,
            };
            t.inbox.push_back(Message::Hello {
                protocol: PROTOCOL_VERSION,
                client: ClientId::new("hub").unwrap(),
                versions: Vec::new(),
                seq: 1,
                ack: None,
            });
            let out = s.pump(&mut docs, &mut t).unwrap();
            assert_eq!(out.errors.len(), n);
            assert_eq!(s.too_large.len(), n);
            (0..runs)
                .map(|_| {
                    let start = Instant::now();
                    let out = s.pump(&mut docs, &mut t).unwrap();
                    let took = start.elapsed();
                    assert!(out.errors.is_empty(), "{:?}", out.errors);
                    took
                })
                .min()
                .unwrap()
        };
        let small = per_pump(1000, 20);
        let large = per_pump(8000, 10);
        let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-9);
        assert!(
            ratio < 30.0,
            "8 times the documents took {ratio:.0} times as long ({small:?}, {large:?})"
        );
    }

    /// A `Hello` that does not fit (it lists many documents) is a link error:
    /// the link cannot work without it, so `pump` returns it (a `Connection`
    /// reconnects with backoff, a relay drops the peer). Our presence is
    /// skipped like document data (spec 2.4 step 3): reported once, not sent
    /// again until it changes, and the link goes on; otherwise a viewer
    /// selecting many layers on a hub with a small read-only limit would
    /// reconnect for ever.
    #[test]
    fn a_hello_that_does_not_fit_fails_the_pump_and_presence_is_skipped() {
        let session = |presence: Option<&str>| {
            let mut s = SyncSession::new(SessionConfig::new(ClientId::new("app").unwrap()));
            if let Some(name) = presence {
                s.set_presence(PresenceState {
                    name: name.to_owned(),
                    ..PresenceState::default()
                });
            }
            s
        };
        // What the first pump sends: its `Hello` and presence, and their sizes.
        let first = |docs: &mut MemDocs, presence: Option<&str>| {
            let mut t = Lagging::default();
            session(presence).pump(docs, &mut t).unwrap();
            let size = |hello: bool| {
                t.sent
                    .iter()
                    .find(|m| matches!(m, Message::Hello { .. }) == hello)
                    .map(Message::encoded_len)
            };
            (size(true).unwrap(), size(false))
        };
        let too_large = |errors: &[SyncError]| {
            errors
                .iter()
                .filter(|e| matches!(e, SyncError::MessageTooLarge { doc: None, .. }))
                .count()
        };
        let presence_sent = |t: &mut Lagging| {
            let n = t
                .sent
                .iter()
                .filter(|m| matches!(m, Message::Presence { .. }))
                .count();
            t.sent.clear();
            n
        };

        // A `Hello` of five documents over the limit: the link cannot work.
        let mut docs = five_docs();
        let (hello, _) = first(&mut docs, None);
        let mut t = Lagging {
            max: Some(hello - 1),
            ..Lagging::default()
        };
        match session(None).pump(&mut docs, &mut t) {
            Err(SyncError::MessageTooLarge {
                doc: None, size, ..
            }) => assert_eq!(size, hello),
            r => panic!("{r:?}"),
        }
        assert!(t.sent.is_empty());

        // Presence over the limit, after a `Hello` that fits: skipped and
        // reported once, the link goes on.
        let mut docs = MemDocs::new();
        let name = "n".repeat(200);
        let (hello, presence) = first(&mut docs, Some(&name));
        let presence = presence.unwrap();
        assert!(hello < presence);
        let mut t = Lagging {
            max: Some(presence - 1),
            ..Lagging::default()
        };
        let mut s = session(Some(&name));
        let start = Instant::now();
        assert!(!s.presence_too_large());
        let out = s.pump_at(&mut docs, &mut t, start).unwrap();
        assert_eq!(too_large(&out.errors), 1, "{:?}", out.errors);
        assert!(s.presence_too_large());
        assert!(
            matches!(t.sent[..], [Message::Hello { .. }]),
            "{:?}",
            t.sent
        );
        t.sent.clear();
        // Heartbeats do not try it again, nor report it again.
        assert_eq!(t.refused, 1);
        let heartbeat = s.config.presence_heartbeat;
        for i in 1..4 {
            let out = s.pump_at(&mut docs, &mut t, start + heartbeat * i).unwrap();
            assert_eq!(too_large(&out.errors), 0, "{:?}", out.errors);
            assert_eq!(presence_sent(&mut t), 0);
        }
        assert_eq!(t.refused, 1, "a heartbeat tried it again");
        // A changed presence that still does not fit: tried, not reported again.
        s.set_presence(PresenceState {
            name: "m".repeat(200),
            ..PresenceState::default()
        });
        let out = s.pump_at(&mut docs, &mut t, start + heartbeat * 4).unwrap();
        assert_eq!(too_large(&out.errors), 0, "{:?}", out.errors);
        assert_eq!(presence_sent(&mut t), 0);
        // One that fits goes out, and heartbeats resume.
        s.set_presence(PresenceState {
            name: "short".to_owned(),
            ..PresenceState::default()
        });
        s.pump_at(&mut docs, &mut t, start + heartbeat * 5).unwrap();
        assert_eq!(presence_sent(&mut t), 1);
        assert!(!s.presence_too_large());
        s.pump_at(&mut docs, &mut t, start + heartbeat * 6).unwrap();
        assert_eq!(presence_sent(&mut t), 1);
        // Too large again after one fitted: reported again.
        s.set_presence(PresenceState {
            name: name.clone(),
            ..PresenceState::default()
        });
        let out = s.pump_at(&mut docs, &mut t, start + heartbeat * 7).unwrap();
        assert_eq!(too_large(&out.errors), 1, "{:?}", out.errors);
        assert_eq!(presence_sent(&mut t), 0);
        // A new link starts over: tried again at once, and reported again
        // while it still does not fit.
        s.reset();
        assert!(!s.presence_too_large());
        let out = s.pump_at(&mut docs, &mut t, start + heartbeat * 7).unwrap();
        assert_eq!(too_large(&out.errors), 1, "{:?}", out.errors);
        assert_eq!(presence_sent(&mut t), 0);
        // One with a larger limit takes it.
        s.reset();
        t.max = None;
        s.pump_at(&mut docs, &mut t, start + heartbeat * 7).unwrap();
        assert_eq!(presence_sent(&mut t), 1);
        // "Left" goes out on a link that took no presence.
        t.max = Some(presence - 1);
        s.reset();
        let out = s.pump_at(&mut docs, &mut t, start + heartbeat * 8).unwrap();
        assert_eq!(too_large(&out.errors), 1, "{:?}", out.errors);
        t.sent.clear();
        s.clear_presence();
        assert!(!s.presence_too_large());
        s.pump_at(&mut docs, &mut t, start + heartbeat * 8).unwrap();
        assert!(
            t.sent
                .iter()
                .any(|m| matches!(m, Message::Presence { state: None, .. })),
            "{:?}",
            t.sent
        );
    }

    /// A remote too old for branches (protocol 1, a hub that was not
    /// upgraded) is never sent branch documents. `unsynced` counts one then
    /// only with ops the remote does not have of the main line's document
    /// of the same sublayer: a branch never edited (main's history up to its
    /// base) does not, one with edits does, until they are merged into main
    /// and main went out, and again once edited after that. After
    /// `forget_unconfirmed` it is what the remote confirmed of main that
    /// counts; after `reset`, until the next `Hello`, nothing is withheld
    /// and everything counts. A remote that knows branches (protocol 2) is
    /// sent them, and each counts by its own key.
    #[test]
    fn a_remote_too_old_for_branches_counts_only_edits_on_them_as_unsynced() {
        use bae_model::SublayerId;
        use bae_model::loro::{ExportMode, LoroDoc};
        let root = DocKey::sublayer(&SublayerId::root());
        let branch =
            |id: &str| DocKey::branch(&crate::BranchId::parse(id).unwrap(), &SublayerId::root());
        let (untouched, edited) = (branch("untouched"), branch("edited"));
        // An edit of `doc` with a peer of its own, as every line's document
        // writes with its own.
        let edit = |docs: &mut MemDocs, doc: &DocKey, v: i64| {
            let d = LoroDoc::new();
            d.get_map("m").insert("v", v).unwrap();
            d.commit();
            docs.import(doc, &d.export(ExportMode::Snapshot).unwrap())
                .unwrap();
        };
        let snapshot = |docs: &MemDocs, doc: &DocKey| {
            docs.get(doc).unwrap().export(ExportMode::Snapshot).unwrap()
        };
        let set = |keys: &[&DocKey]| keys.iter().map(|&k| k.clone()).collect::<BTreeSet<_>>();
        let unsynced = |s: &SyncSession, docs: &MemDocs| -> BTreeSet<DocKey> {
            s.unsynced(docs).into_iter().collect()
        };
        for protocol in [1, BRANCHES_SINCE] {
            let old = protocol < BRANCHES_SINCE;
            let mut docs = MemDocs::new();
            edit(&mut docs, &root, 1);
            let base = docs.version(&root).unwrap();
            // Two branches forked from main at `base`, one edited since; main
            // edited since too.
            let main = snapshot(&docs, &root);
            docs.load(untouched.clone(), &main).unwrap();
            docs.load(edited.clone(), &main).unwrap();
            edit(&mut docs, &edited, 2);
            edit(&mut docs, &root, 3);

            let mut config = SessionConfig::new(ClientId::new("app").unwrap());
            config.hello_interval = None;
            let mut s = SyncSession::new(config);
            let mut t = Lagging::default();
            s.pump(&mut docs, &mut t).unwrap();
            assert!(!s.withholds_branches(), "before the remote's Hello");
            assert_eq!(unsynced(&s, &docs), set(&[&root, &untouched, &edited]));
            // The remote has main as it was at the branches' base.
            t.inbox.push_back(Message::Hello {
                protocol,
                client: ClientId::new("hub").unwrap(),
                versions: vec![(root.clone(), base.clone())],
                seq: 1,
                ack: None,
            });
            for _ in 0..3 {
                s.pump(&mut docs, &mut t).unwrap();
            }
            assert_eq!(s.withholds_branches(), old, "protocol {protocol}");
            let sent = t.data_sent();
            assert!(sent.contains(&root.to_string()), "{sent:?}");
            if old {
                assert!(!sent.iter().any(|d| d.starts_with("@branch")), "{sent:?}");
                // The edits on the branch are only here.
                assert_eq!(unsynced(&s, &docs), set(&[&edited]));
                // Merged into main, and main went out: the remote has them.
                let ops = snapshot(&docs, &edited);
                docs.import(&root, &ops).unwrap();
                s.pump(&mut docs, &mut t).unwrap();
                assert!(s.unsynced(&docs).is_empty(), "{:?}", s.unsynced(&docs));
                // Edited again since.
                edit(&mut docs, &edited, 4);
                s.pump(&mut docs, &mut t).unwrap();
                assert_eq!(unsynced(&s, &docs), set(&[&edited]));
                assert!(!t.data_sent().iter().any(|d| d.starts_with("@branch")));
            } else {
                assert!(sent.contains(&untouched.to_string()), "{sent:?}");
                assert!(sent.contains(&edited.to_string()), "{sent:?}");
                assert!(s.unsynced(&docs).is_empty(), "{:?}", s.unsynced(&docs));
            }
            // The link failed: what the remote confirmed counts, main as it
            // was at the base. Still the old link's protocol.
            s.forget_unconfirmed();
            assert_eq!(s.withholds_branches(), old);
            let expected = if old {
                set(&[&root, &edited])
            } else {
                set(&[&root, &untouched, &edited])
            };
            assert_eq!(unsynced(&s, &docs), expected, "protocol {protocol}");
            // A new link, before its remote's `Hello`.
            s.reset();
            assert!(!s.withholds_branches());
            assert_eq!(unsynced(&s, &docs), set(&[&root, &untouched, &edited]));
        }
    }

    /// [`Replaceable`] documents, some of which cannot be exported (Loro
    /// cannot encode that much: over 4 GiB, spec 4.2); counts the attempts.
    #[derive(Default)]
    struct Unexportable {
        docs: Replaceable,
        failing: BTreeSet<DocKey>,
        updates_tried: std::cell::Cell<usize>,
        snapshots_tried: std::cell::Cell<usize>,
    }

    impl DocSet for Unexportable {
        fn doc_keys(&self) -> Vec<DocKey> {
            self.docs.doc_keys()
        }

        fn version(&self, doc: &DocKey) -> Option<VersionVector> {
            self.docs.version(doc)
        }

        fn export_updates(
            &self,
            doc: &DocKey,
            since: &VersionVector,
        ) -> Result<Vec<u8>, SyncError> {
            if self.failing.contains(doc) {
                self.updates_tried.set(self.updates_tried.get() + 1);
                return Err(SyncError::Crdt("cannot encode that much".into()));
            }
            self.docs.export_updates(doc, since)
        }

        fn export_snapshot(&self, doc: &DocKey) -> Result<Vec<u8>, SyncError> {
            if self.failing.contains(doc) {
                self.snapshots_tried.set(self.snapshots_tried.get() + 1);
                return Err(SyncError::Crdt("cannot encode that much".into()));
            }
            self.docs.export_snapshot(doc)
        }

        fn import(&mut self, doc: &DocKey, data: &[u8]) -> Result<Imported, SyncError> {
            self.docs.import(doc, data)
        }
    }

    /// The remote says hello (lists nothing) and the session pumps a few
    /// times; the errors of those pumps.
    fn hello_and_pump(s: &mut SyncSession, docs: &mut Unexportable, t: &mut Lagging) -> usize {
        t.inbox
            .push_back(Message::hello(ClientId::new("folder").unwrap(), Vec::new()));
        let mut errors = 0;
        for _ in 0..5 {
            errors += s.pump(docs, t).unwrap().errors.len();
        }
        errors
    }

    /// A document whose update cannot be exported at all is tried once, the
    /// failure reported once, and not tried again on later pumps nor on a
    /// new link: each attempt would encode up to the whole document on the
    /// thread that owns the stage before failing, and a shared folder's
    /// session sends every 300 ms. It stays unsynced and is listed by
    /// `too_large`; the other document goes out. Tried again once the
    /// remote has more of the ops it lacked, or once the document is
    /// replaced.
    #[test]
    fn a_document_that_cannot_be_exported_is_not_tried_again() {
        let mut docs = Unexportable::default();
        docs.docs.put("a", text(1, 100));
        docs.docs.put("b", text(2, 100));
        docs.failing.insert(key("a"));
        let mut config = SessionConfig::new(ClientId::new("app").unwrap());
        config.hello_interval = None;
        let mut s = SyncSession::new(config);
        let mut t = Lagging::default();
        assert_eq!(
            hello_and_pump(&mut s, &mut docs, &mut t),
            1,
            "reported once"
        );
        assert_eq!(docs.updates_tried.get(), 1);
        assert_eq!(t.data_sent(), ["b"]);
        assert_eq!(s.unsynced(&docs), [key("a")]);
        assert_eq!(s.too_large(&docs), [key("a")]);
        // Edits only make it larger.
        docs.docs.0[&key("a")].get_map("m").insert("w", 2).unwrap();
        docs.docs.0[&key("a")].commit();
        for _ in 0..5 {
            s.pump(&mut docs, &mut t).unwrap();
        }
        assert_eq!(docs.updates_tried.get(), 1, "not on later pumps");
        // A new link.
        s.reset();
        assert_eq!(hello_and_pump(&mut s, &mut docs, &mut t), 0);
        assert_eq!(docs.updates_tried.get(), 1, "nor on a new link");
        assert_eq!(s.too_large(&docs), [key("a")]);

        // The remote got some of its ops another way: it may fit now.
        let version = docs.version(&key("a")).unwrap();
        t.inbox.push_back(Message::hello(
            ClientId::new("folder").unwrap(),
            vec![(key("a"), version)],
        ));
        s.pump(&mut docs, &mut t).unwrap();
        assert!(s.unsynced(&docs).is_empty(), "it has everything now");
        assert!(s.too_large(&docs).is_empty());

        // Replaced under the same key: another document, tried at once.
        s.reset();
        docs.docs.put("a", text(3, 100));
        hello_and_pump(&mut s, &mut docs, &mut t);
        assert_eq!(docs.updates_tried.get(), 2);
        docs.failing.clear();
        docs.docs.put("a", text(4, 100));
        hello_and_pump(&mut s, &mut docs, &mut t);
        assert!(t.data_sent().contains(&"a".to_owned()));
        assert!(s.too_large(&docs).is_empty());
    }

    /// A snapshot that cannot be exported at all (a shared folder's repair
    /// of a document over 4 GiB, asked for again every minute) is tried
    /// once and reported once; later requests, also on a new link, are not
    /// answered nor kept, until the document is replaced.
    #[test]
    fn a_snapshot_that_cannot_be_exported_is_not_tried_again() {
        let mut docs = Unexportable::default();
        docs.docs.put("a", text(1, 100));
        let mut config = SessionConfig::new(ClientId::new("app").unwrap());
        config.hello_interval = None;
        let mut s = SyncSession::new(config);
        let mut t = Lagging::default();
        let version = docs.version(&key("a")).unwrap();
        // The folder has the document: only snapshots are asked for.
        let hello = || {
            Message::hello(
                ClientId::new("folder").unwrap(),
                vec![(key("a"), version.clone())],
            )
        };
        let request = || Message::SnapshotRequest { doc: key("a") };
        docs.failing.insert(key("a"));
        t.inbox.push_back(hello());
        t.inbox.push_back(request());
        let errors = s.pump(&mut docs, &mut t).unwrap().errors.len();
        assert_eq!((errors, docs.snapshots_tried.get()), (1, 1));
        for _ in 0..3 {
            t.inbox.push_back(request());
            assert!(s.pump(&mut docs, &mut t).unwrap().errors.is_empty());
        }
        assert_eq!(s.pending_snapshot_requests(), 0, "not kept");
        s.reset();
        t.inbox.push_back(hello());
        t.inbox.push_back(request());
        s.pump(&mut docs, &mut t).unwrap();
        assert_eq!(docs.snapshots_tried.get(), 1, "nor on a new link");
        // Replaced under the same key: answered.
        docs.failing.clear();
        docs.docs.put("a", text(2, 100));
        t.inbox.push_back(request());
        s.pump(&mut docs, &mut t).unwrap();
        assert!(
            t.sent
                .iter()
                .any(|m| matches!(m, Message::Snapshot { doc, .. } if *doc == key("a")))
        );
    }
}

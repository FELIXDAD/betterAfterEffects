//! [`Transport`]: how protocol messages reach the other side.

use std::path::PathBuf;

use std::collections::BTreeSet;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use crate::error::SyncError;
use crate::protocol::{DocKey, Message};
use bae_model::loro::LoroDoc;

/// What this client may do with the project, as the remote grants it (a hub
/// token's rights, a shared folder's permissions).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Access {
    /// Not known: never connected yet, or a hub that does not say. Edits are
    /// sent (the remote decides).
    #[default]
    Unknown,
    /// The remote does not take our edits (a read-only hub token, a shared
    /// folder this user cannot write). Grey out editing; local edits are not
    /// sent.
    Read,
    /// Edits are accepted.
    Write,
}

impl Access {
    /// `unknown`, `read` or `write`.
    pub fn as_str(self) -> &'static str {
        match self {
            Access::Unknown => "unknown",
            Access::Read => "read",
            Access::Write => "write",
        }
    }

    /// `read` / `write` (any letter case); anything else is
    /// [`Access::Unknown`].
    pub fn parse(s: &str) -> Access {
        if s.trim().eq_ignore_ascii_case("read") {
            Access::Read
        } else if s.trim().eq_ignore_ascii_case("write") {
            Access::Write
        } else {
            Access::Unknown
        }
    }

    /// Whether local edits are sent: everything but [`Access::Read`].
    pub fn can_write(self) -> bool {
        self != Access::Read
    }
}

/// Why a link takes edits of a document but does not write them
/// ([`LinkNotes::not_written`]; the shared folder, spec 4.3).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotWritten {
    /// Our log of it is of format `version`, newer than this build reads (a
    /// newer BAE ran as this client ID, then this older one: a downgrade).
    /// Nothing is written for it on this link; a newer build writes the
    /// edits.
    NewerFormat { version: u64 },
    /// Our log of it lacks edits and has to be rewritten from a snapshot,
    /// but the snapshot is larger than a log record (1 GiB): `size` bytes,
    /// or at least that when the edits the log lacks were one update of
    /// `size` bytes over the limit (the snapshot holds them all, so it was
    /// not even exported). Nothing more is written for it on this link (the
    /// log has a gap, and deltas after it would claim ops it lacks), unless
    /// a snapshot that fits comes after all.
    TooLarge { size: u64 },
    /// Our log of it lacks edits (it was deleted, cut short or replaced
    /// underneath us, a write to it failed, or a snapshot too large to write
    /// held edits in no file) and is being rewritten from a snapshot the
    /// link asked its session for.
    /// Usually gone within a poll or two (not if the session cannot export
    /// the snapshot: a Loro snapshot over 4 GiB, spec 4.2).
    Rewriting,
    /// Its log would be the same file as our log of another document: their
    /// names differ only in case or Unicode normalization form, which file
    /// names on macOS, Windows and most SMB shares ignore (spec 4.1; two
    /// machines made such sublayers, or an earlier version did). The document
    /// whose log was there first keeps the file. Nothing is written for this
    /// one on this link, and `close` fails if edits to it were sent.
    SameFiles,
}

/// What a transport works around without failing the link, for display
/// ([`Transport::notes`], [`crate::Connection::link_notes`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkNotes {
    /// The most recent problem the transport skipped and went on (an
    /// unreadable file, a network hiccup, a log it may not write). Kept until
    /// another one replaces it, so it may be about something that has passed:
    /// show it as "last problem", not as the state of the link.
    pub last_error: Option<String>,
    /// Documents this link takes edits of but does not write (yet), and why
    /// (the shared folder, spec 4.3); each document at most once. Their
    /// edits stay local until written: [`crate::Connection`] counts them as
    /// unsynced, and other clients do not see them. [`Transport::close`]
    /// fails while a document is listed as [`NotWritten::Rewriting`] or
    /// [`NotWritten::TooLarge`], and for one of [`NotWritten::NewerFormat`]
    /// whose edits were sent. `Rewriting` usually ends within a poll or
    /// two; `TooLarge` lasts for the rest of this link unless a snapshot
    /// that fits comes; `NewerFormat` until a newer build writes them.
    pub not_written: Vec<(DocKey, NotWritten)>,
    /// Those of them as [`NotWritten::TooLarge`] because one update was larger
    /// than a log record: the same update does not fit on the next link to
    /// this folder either, so the session keeps it
    /// (`SyncSession::not_taken`). Not those whose log only has to be
    /// rewritten and whose snapshot is too large: a new link sends what the
    /// log lacks, which may be little.
    pub updates_too_large: Vec<DocKey>,
    /// Documents whose log is written as usual but not compacted: their
    /// snapshot is larger than a log record (1 GiB), so no snapshot is asked
    /// for to compact the log, which keeps growing with edits (spec 4.3).
    /// Only a hint: they do not count as unsynced and `close` does not fail
    /// for them. Listed until a snapshot that fits is written on this link
    /// (one asked for to repair the log, for example). If the log falls
    /// behind meanwhile, the document is also in `not_written` as
    /// [`NotWritten::Rewriting`] until the repair; if the repair's snapshot
    /// does not fit either, it leaves this list and is only in
    /// `not_written`, as [`NotWritten::TooLarge`]. Found to be of a newer
    /// format, it is only in `not_written`, as [`NotWritten::NewerFormat`].
    pub not_compacted: Vec<DocKey>,
    /// Documents whose log of ours another program keeps open, so that it
    /// cannot be read (Windows; a virus scanner, a backup): what is in it did
    /// not come yet, and neither does the folder's `Hello`. Read as soon as
    /// it can be (spec 4.3).
    pub unread: Vec<DocKey>,
    /// About the file of a project that is one.
    pub file: FileNotes,
}

/// What a link knows of the file of a project that is one (spec 4.10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileNotes {
    /// The logs of others hold edits that are not in the file yet: nobody
    /// saved since. Then the file has to get them when the last one closes
    /// the project, whoever that is.
    pub others_unsaved: bool,
    /// The file was renamed since the link was made for the path it had: the
    /// link goes on with it there, and so should whoever shows the project.
    pub moved_to: Option<PathBuf>,
    /// The folder next to the file held edits of another project that was
    /// there before (BAE ended without closing it). They are in this folder
    /// now, for when that project is back.
    pub set_aside: Option<PathBuf>,
}

impl LinkNotes {
    pub fn is_empty(&self) -> bool {
        self.last_error.is_none()
            && self.not_written.is_empty()
            && self.not_compacted.is_empty()
            && self.unread.is_empty()
    }
}

/// Moves [`Message`]s between this client and one remote (the shared folder, the
/// hub, or a peer). Both calls must not block: [`crate::SyncSession::pump`] runs on
/// the thread that owns the stage. Transports with slow I/O (SMB, network) do it on
/// a background thread and hand messages over through queues.
///
/// Delivery may be lossy, duplicated or reordered; the session repairs that with
/// periodic `Hello`s. Problems a transport can recover from itself (a corrupt log
/// record, a dropped frame) should not be returned as errors; an error means the
/// link is unusable until the caller reconnects.
pub trait Transport {
    fn send(&mut self, msg: Message) -> Result<(), SyncError>;
    /// Send a snapshot of `source`, the document `doc`, that this transport
    /// exports on its own thread when its turn comes, after what was sent
    /// before: it holds all `source` holds now, and maybe later edits. A whole
    /// document takes tens of milliseconds to export, which the thread that
    /// owns the stage does not have. One that cannot be exported is not sent
    /// and shows in the [`notes`](Self::notes).
    ///
    /// `false`: not taken; export it and [`send`](Self::send) it. That is the
    /// default, and right for a transport without a thread, or with a
    /// [`max_message_size`](Self::max_message_size) (too large a message is
    /// refused at once).
    fn send_snapshot_of(&mut self, doc: &DocKey, source: &LoroDoc) -> bool {
        let _ = (doc, source);
        false
    }
    /// The next received message, or `None` if nothing is waiting.
    fn recv(&mut self) -> Result<Option<Message>, SyncError>;
    /// Finish delivering what was sent, then close the link: the place to see
    /// whether the last messages arrived when `send` only queues them (as in
    /// [`crate::ThreadedTransport`], whose thread writes them later, or a hub
    /// connection, whose socket takes them as it can). Returns the first error
    /// the transport hit that [`recv`](Self::recv) has not returned yet. May
    /// block until the I/O is done; the transport is unusable after.
    ///
    /// The default does nothing: right for transports whose `send` finishes
    /// its I/O before returning.
    fn close(&mut self) -> Result<(), SyncError> {
        Ok(())
    }
    /// About how many bytes were handed to [`send`](Self::send) and have not
    /// left yet: they wait in a write buffer (a hub connection whose peer reads
    /// slowly) or a queue ([`crate::ThreadedTransport`], whose thread has not
    /// written them yet). A session sends no document data while this is over
    /// [`crate::SessionConfig::max_backlog`] and goes on once it drained, so a
    /// slow link is not handed the same data again and again (flow control).
    ///
    /// The default, 0, is right for transports whose `send` finishes its I/O
    /// before returning.
    fn backlog(&self) -> usize {
        0
    }
    /// Problems this transport works around without failing the link
    /// ([`LinkNotes`]). The default: none.
    fn notes(&self) -> LinkNotes {
        LinkNotes::default()
    }
    /// A counter that changes whenever [`notes`](Self::notes) may have
    /// changed, so a caller that looks often ([`crate::ThreadedTransport`]'s
    /// thread looks after every call) copies the notes only when they did.
    /// The default: 0, never changes.
    fn notes_seq(&self) -> u64 {
        0
    }
    /// The largest message [`send`](Self::send) takes
    /// ([`Message::encoded_len`]). A larger one fails with
    /// [`SyncError::MessageTooLarge`] at once: nothing is sent or queued, and
    /// the link stays usable (a session skips a document whose data does not
    /// fit, or its presence, and sends the rest, `docs/spec/sync.md` §2.4; a
    /// `Hello` that does not fit fails its pump like a link error). A hub
    /// link's is its `HubLimits::max_message`, or less if the hub said it
    /// takes less. Must not change while the transport is in use
    /// ([`crate::ThreadedTransport`] reads it once). The default, `None`: no
    /// limit.
    fn max_message_size(&self) -> Option<usize> {
        None
    }
    /// The documents the session on this link still holds: its
    /// [`crate::DocSet`]'s keys. [`crate::Connection::close`] passes them
    /// before its last pump, so they arrive before
    /// [`close`](Self::close). A transport with per-document state (the
    /// shared folder, spec 4.3) then fails `close` only for unwritten edits
    /// of these documents: those of a deleted branch or a sublayer removed
    /// from the stack are given up, as [`crate::Closing::unsynced`] does.
    /// Nothing of the other documents' state is dropped. Until this is
    /// called every document counts; the default ignores it.
    fn set_held_docs(&mut self, docs: &BTreeSet<DocKey>) {
        let _ = docs;
    }
    /// `doc` is gone for good ([`crate::DocSet::retired`]: a deleted
    /// branch's), and the remote listed it: a transport may drop what it
    /// keeps for it. A shared folder deletes its own log of it and reads
    /// the others' no more (spec 5.7). The session calls it once per link
    /// and document; the default ignores it.
    fn forget(&mut self, doc: &DocKey) {
        let _ = doc;
    }
    /// Tell the other side this end is going away, without dropping what it
    /// already sent: send nothing more (later sends are dropped), and keep
    /// delivering what arrives until the other side closes too, when `recv`
    /// fails with [`SyncError::Closed`]. A hub does this before it shuts
    /// down (spec 3.1): a client that sent its last edits and closes at the
    /// same moment would otherwise get the hub's closing frame as the
    /// answer to its own, report the close as confirmed, and lose edits the
    /// hub never read. True if this transport does that (a hub link,
    /// [`crate::HubTransport`]); the default, false, does nothing.
    fn start_closing(&mut self) -> bool {
        false
    }
}

/// [`SyncError::MessageTooLarge`] if `msg` is over `max`.
pub(crate) fn check_size(msg: &Message, max: Option<usize>) -> Result<(), SyncError> {
    let Some(max) = max else {
        return Ok(());
    };
    let size = msg.encoded_len();
    if size > max {
        return Err(SyncError::MessageTooLarge {
            doc: msg.doc().cloned(),
            size,
            max,
        });
    }
    Ok(())
}

impl<T: Transport + ?Sized> Transport for Box<T> {
    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        (**self).send(msg)
    }
    fn send_snapshot_of(&mut self, doc: &DocKey, source: &LoroDoc) -> bool {
        (**self).send_snapshot_of(doc, source)
    }
    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        (**self).recv()
    }
    fn close(&mut self) -> Result<(), SyncError> {
        (**self).close()
    }
    fn backlog(&self) -> usize {
        (**self).backlog()
    }
    fn notes(&self) -> LinkNotes {
        (**self).notes()
    }
    fn notes_seq(&self) -> u64 {
        (**self).notes_seq()
    }
    fn max_message_size(&self) -> Option<usize> {
        (**self).max_message_size()
    }
    fn set_held_docs(&mut self, docs: &BTreeSet<DocKey>) {
        (**self).set_held_docs(docs);
    }
    fn forget(&mut self, doc: &DocKey) {
        (**self).forget(doc);
    }
    fn start_closing(&mut self) -> bool {
        (**self).start_closing()
    }
}

/// One end of an in-process, lossless link (tests, in-process agents).
#[derive(Debug)]
pub struct MemoryTransport {
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl MemoryTransport {
    /// Two connected ends.
    pub fn pair() -> (MemoryTransport, MemoryTransport) {
        let (a_tx, b_rx) = mpsc::channel();
        let (b_tx, a_rx) = mpsc::channel();
        (
            MemoryTransport { tx: a_tx, rx: a_rx },
            MemoryTransport { tx: b_tx, rx: b_rx },
        )
    }
}

impl Transport for MemoryTransport {
    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        self.tx.send(msg).map_err(|_| SyncError::Closed)
    }

    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        match self.rx.try_recv() {
            Ok(m) => Ok(Some(m)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(SyncError::Closed),
        }
    }
}

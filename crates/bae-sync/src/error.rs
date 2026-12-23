use std::path::PathBuf;

use bae_model::ModelError;

/// Errors of the sync layer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SyncError {
    #[error("invalid client ID {0:?}: use 1-64 ASCII letters, digits, '_' or '-'")]
    InvalidClientId(String),
    #[error("invalid document key {0:?}")]
    InvalidDocKey(String),
    #[error("malformed message: {0}")]
    Decode(String),
    /// A message type from a newer protocol version; receivers skip it.
    #[error("unknown message type {0}")]
    UnknownMessage(u8),
    #[error("peer speaks sync protocol {theirs}, this build speaks {ours}")]
    ProtocolMismatch { ours: u32, theirs: u32 },
    #[error("CRDT error: {0}")]
    Crdt(String),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("transport closed")]
    Closed,
    #[error("client ID {0} is already in use by another session on this project")]
    ClientIdInUse(crate::ClientId),
    #[error("{0} is not a project directory")]
    NotADirectory(PathBuf),
    /// [`crate::DirConfig::first`]: nobody shared the project folder yet and
    /// this user may not write in it (no `updates/`, and it cannot be made).
    #[error("nobody shares {path} yet and it cannot be written: {source}")]
    NotShared {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("hub connection: {0}")]
    Hub(String),
    /// A message is larger than the link takes in one piece
    /// ([`crate::Transport::max_message_size`]: a hub link's `max_message`,
    /// or less if the other side said it takes less). Nothing was sent and the
    /// link is still usable. For document data a session skips only that
    /// document and goes on with the others (`docs/spec/sync.md` §2.4 step
    /// 3): an update is reported in `PumpOutcome::errors`, listed by
    /// `SyncSession::too_large` and as unsynced, and tried again only when it
    /// may fit now; a snapshot answer is only reported, and that document's
    /// snapshot requests are not answered on this link until `reset` or until
    /// it is replaced. Presence (`doc` is `None`; it grows with the selection
    /// and `editing` lists) is skipped too: ours is not sent until it
    /// changes, and a relay does not forward another client's to this peer
    /// until one of theirs fits; others just do not see it. A `Hello` (`doc`
    /// is `None`) cannot be skipped, the link does not work without it:
    /// `SyncSession::pump` returns the error like a link failure
    /// (`Connection` reconnects with backoff, `Relay` drops the peer). That
    /// only happens on a link that takes less than a `Hello`, which grows
    /// with the documents and the sessions that edited them.
    /// `doc`: the document of the message, if it has one.
    #[error(
        "message of {size} bytes{} is over the link's limit of {max} bytes per message",
        doc.as_ref().map(|d| format!(" for document {d}")).unwrap_or_default()
    )]
    MessageTooLarge {
        doc: Option<crate::DocKey>,
        size: usize,
        max: usize,
    },
    /// The hub answered the WebSocket handshake with an HTTP error instead of
    /// accepting it. `bae-hub` uses 401 (bad or missing token), 403 (the token
    /// may not open this project), 404 (no such project, and the token may not
    /// create it), 400 (invalid project ID) and 503 (shutting down).
    /// `message` is the hub's `{"error": ...}` text when it arrived with the
    /// response, else the status' standard reason.
    #[error("hub refused the connection: {status} {message}")]
    HubRefused { status: u16, message: String },
    #[error("no named version {0}")]
    UnknownCheckpoint(String),
    #[error("no branch {0}")]
    UnknownBranch(String),
    /// The version includes ops of sublayer `.0` that have not arrived here yet.
    #[error("that version of sublayer {0} is not available locally (not synced yet)")]
    VersionNotAvailable(bae_model::SublayerId),
    /// A rollback of one prim (`RevertScope::Prim`) would restore `path`,
    /// but its parent at that version no longer exists, is outside the scope,
    /// and no prim has the parent's old path: there is nowhere to put it.
    /// `revert` names the top-most such ancestor: roll that back first (or
    /// the whole sublayer or project). Nothing was changed.
    #[error(
        "cannot restore {path} in sublayer {sublayer}: its parent no longer exists; \
         revert {revert} first (or the whole sublayer)"
    )]
    RevertParentGone {
        sublayer: bae_model::SublayerId,
        /// The prim's path at that version.
        path: bae_model::PrimPath,
        /// The top-most ancestor (path at that version) that is gone now.
        revert: bae_model::PrimPath,
    },
    /// [`crate::activity::undo_one`]: the entry moved a prim or edited
    /// several, which only go back with everything after them
    /// ([`crate::activity::go_back`]).
    #[error("this edit can only be taken back with everything after it")]
    CannotUndoOne,
    /// [`crate::activity::undo_one`]: the prim whose properties the entry
    /// changed has been deleted since. Nothing was changed.
    #[error("what this edit changed has been deleted since")]
    UndoTargetGone,
    /// [`crate::activity::undo_one`]: a prim the entry deleted was in a prim
    /// that has been deleted since: there is nowhere to put it back. Nothing
    /// was changed.
    #[error("what this edit deleted was in something that has been deleted since")]
    UndoParentGone,
    /// [`crate::read_logs`]: a shared folder's log of a document being read
    /// is of a newer format than this build reads (a newer BAE wrote it), so
    /// the edits in it cannot be read. `path` is the first such log.
    #[error(
        "{path} was written by a newer version of BAE (log format {version}): the edits in it \
         cannot be read; open the project with that version"
    )]
    NewerLog { path: PathBuf, version: u64 },
    /// [`crate::read_logs`]: the shared folder kept changing while it was
    /// read (logs being rewritten or taken over, records arriving out of
    /// order) and no consistent state was found in the time allowed. Nothing
    /// is wrong with the folder: reading it again usually succeeds.
    #[error("{0} kept changing while it was read: try again")]
    FolderBusy(PathBuf),
}

impl SyncError {
    pub(crate) fn io(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> SyncError + '_ {
        move |source| SyncError::Io {
            path: path.to_owned(),
            source,
        }
    }

    /// The error a shared folder's `close` returns for edits it took but
    /// did not write ([`crate::LinkNotes::not_written`]: a log still being
    /// rewritten, a snapshot too large to rewrite it with, a log of a newer
    /// format): a [`SyncError::Io`] at that document's log `path` saying
    /// `why`, although no read or write failed
    /// ([`is_not_written`](Self::is_not_written)).
    pub fn not_written(path: PathBuf, why: impl Into<String>) -> SyncError {
        SyncError::Io {
            path,
            source: std::io::Error::other(NotWrittenEdits(why.into())),
        }
    }

    /// Whether this is [`not_written`](Self::not_written)'s error: edits
    /// the link took were not written, rather than a read or write that
    /// failed (e.g. a full or unwritable disk). Behind a
    /// [`crate::ThreadedTransport`] (the app, the hub), a shared folder's
    /// `close` returns the first error its worker met that `recv` has not
    /// returned: a write that failed in the last sends (which also leaves
    /// its document not written) comes first, and is not this. A bare
    /// [`crate::DirTransport`] returns a failed write's error from that
    /// `send`, and from `close` only this.
    pub fn is_not_written(&self) -> bool {
        matches!(
            self,
            SyncError::Io { source, .. }
                if source.get_ref().is_some_and(|e| e.is::<NotWrittenEdits>())
        )
    }
}

/// What [`SyncError::not_written`] wraps, so that
/// [`SyncError::is_not_written`] can tell it from I/O errors.
#[derive(Debug)]
struct NotWrittenEdits(String);

impl std::fmt::Display for NotWrittenEdits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotWrittenEdits {}

impl From<bae_model::loro::LoroError> for SyncError {
    fn from(e: bae_model::loro::LoroError) -> Self {
        SyncError::Crdt(e.to_string())
    }
}

impl From<bae_model::loro::LoroEncodeError> for SyncError {
    fn from(e: bae_model::loro::LoroEncodeError) -> Self {
        SyncError::Crdt(e.to_string())
    }
}

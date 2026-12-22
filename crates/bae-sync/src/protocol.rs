//! Sync protocol messages and their binary encoding (`docs/spec/sync.md`).
//!
//! The protocol is the same for every transport: shared-folder logs store encoded
//! [`Message::Updates`] / [`Message::Snapshot`] records, and the hub carries every
//! message as one WebSocket binary frame.

use std::fmt;
use std::sync::Arc;

use bae_model::SublayerId;
use bae_model::loro::VersionVector;

use crate::branch::{BranchId, Line};
use crate::client::ClientId;
use crate::error::SyncError;

/// Version of the sync protocol spoken by this build, sent in [`Message::Hello`].
pub const PROTOCOL_VERSION: u32 = 2;

/// The first protocol version that knows [`DocKey::Branch`]: older peers
/// cannot decode a `Hello` that lists one, so branches are only offered to
/// peers that said at least this.
pub const BRANCHES_SINCE: u32 = 2;

/// A document synchronized by the protocol: one sublayer, or the project history
/// (named versions).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DocKey {
    /// A sublayer of the main line.
    Sublayer(SublayerId),
    /// Named versions, branches and other project-wide history metadata.
    History,
    /// A sublayer of a branch.
    Branch(BranchDoc),
}

/// [`DocKey::Branch`]: which branch, which sublayer, and the wire name.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BranchDoc {
    wire: Arc<str>,
    branch: BranchId,
    sublayer: SublayerId,
}

impl DocKey {
    /// Wire name of [`DocKey::History`]. `@` cannot appear in sublayer IDs.
    pub const HISTORY: &'static str = "@history";
    /// Wire names of [`DocKey::Branch`] start with this, then
    /// `<branch-id>/<sublayer-id>`.
    pub const BRANCH_PREFIX: &'static str = "@branch/";

    pub fn sublayer(id: &SublayerId) -> Self {
        DocKey::Sublayer(id.clone())
    }

    pub fn branch(branch: &BranchId, sublayer: &SublayerId) -> Self {
        DocKey::Branch(BranchDoc {
            wire: format!("{}{branch}/{sublayer}", Self::BRANCH_PREFIX).into(),
            branch: branch.clone(),
            sublayer: sublayer.clone(),
        })
    }

    /// The document of `sublayer` on `line`.
    pub fn in_line(line: &Line, sublayer: &SublayerId) -> Self {
        match line {
            Line::Main => Self::sublayer(sublayer),
            Line::Branch(b) => Self::branch(b, sublayer),
        }
    }

    /// Wire and file-system name: the sublayer ID, `@history`, or
    /// `@branch/<branch-id>/<sublayer-id>`.
    pub fn as_str(&self) -> &str {
        match self {
            DocKey::Sublayer(id) => id.as_str(),
            DocKey::History => Self::HISTORY,
            DocKey::Branch(b) => &b.wire,
        }
    }

    pub fn parse(s: &str) -> Result<Self, SyncError> {
        let invalid = || SyncError::InvalidDocKey(s.to_owned());
        if s == Self::HISTORY {
            return Ok(DocKey::History);
        }
        if let Some(rest) = s.strip_prefix(Self::BRANCH_PREFIX) {
            let (branch, sublayer) = rest.split_once('/').ok_or_else(invalid)?;
            let branch = BranchId::parse(branch).map_err(|_| invalid())?;
            let sublayer = SublayerId::new(sublayer).map_err(|_| invalid())?;
            return Ok(Self::branch(&branch, &sublayer));
        }
        SublayerId::new(s)
            .map(DocKey::Sublayer)
            .map_err(|_| invalid())
    }

    /// The sublayer of a main-line document.
    pub fn as_sublayer(&self) -> Option<&SublayerId> {
        match self {
            DocKey::Sublayer(id) => Some(id),
            _ => None,
        }
    }

    /// The line and sublayer of a sublayer document (not the history).
    pub fn line_sublayer(&self) -> Option<(Line, &SublayerId)> {
        match self {
            DocKey::Sublayer(id) => Some((Line::Main, id)),
            DocKey::History => None,
            DocKey::Branch(b) => Some((Line::Branch(b.branch.clone()), &b.sublayer)),
        }
    }

    pub fn is_branch(&self) -> bool {
        matches!(self, DocKey::Branch(_))
    }
}

impl fmt::Display for DocKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for DocKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DocKey({})", self.as_str())
    }
}

/// One protocol message.
///
/// Version vectors say "the sender has every op up to here": a receiver that already
/// has everything in `version` can skip the payload, and after receiving it knows
/// the sender has at least that much.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum Message {
    /// "This is what I have." Sent on connect and periodically; the receiver answers
    /// with [`Message::Updates`] for whatever the sender is missing. Documents not
    /// listed count as empty.
    Hello {
        protocol: u32,
        client: ClientId,
        versions: Vec<(DocKey, VersionVector)>,
        /// Numbers the sender's `Hello`s (from 1, growing); 0 from senders
        /// that do not count them (older peers, the shared folder).
        seq: u64,
        /// The highest `seq` of the receiver's `Hello`s the sender had taken in
        /// when it wrote this one (0: none yet); `versions` include what the
        /// receiver sent before that `Hello`, as far as it could be imported.
        /// What the receiver sent after it may still be on its way, so
        /// `versions` cannot show it yet: the receiver does not send it again
        /// as long as `versions` show that what it sent before arrived. `None`:
        /// not said (older peers, the shared folder); `versions` is then the
        /// whole truth.
        ack: Option<u64>,
    },
    /// Loro updates for one document. `version`: the sender's version after them.
    Updates {
        doc: DocKey,
        version: VersionVector,
        data: Vec<u8>,
    },
    /// Ask for a full snapshot of `doc` (shared-folder mode uses it to compact the
    /// client's own log).
    SnapshotRequest { doc: DocKey },
    /// A full Loro snapshot (history included) of `doc` at `version`.
    Snapshot {
        doc: DocKey,
        version: VersionVector,
        data: Vec<u8>,
    },
    /// Ephemeral presence of `client` (who is online, what they look at); not part
    /// of any document's history. `seq` grows with every update, receivers keep
    /// the newest. The client counts as gone after `ttl_ms` without an update.
    /// `state`: JSON of [`crate::PresenceState`]; `None` when the client left.
    Presence {
        client: ClientId,
        seq: u64,
        ttl_ms: u32,
        state: Option<Vec<u8>>,
    },
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::Hello {
                protocol,
                client,
                versions,
                seq,
                ack,
            } => f
                .debug_struct("Hello")
                .field("protocol", protocol)
                .field("client", client)
                .field("docs", &versions.len())
                .field("seq", seq)
                .field("ack", ack)
                .finish(),
            Message::Updates { doc, data, .. } => f
                .debug_struct("Updates")
                .field("doc", doc)
                .field("bytes", &data.len())
                .finish_non_exhaustive(),
            Message::SnapshotRequest { doc } => {
                f.debug_struct("SnapshotRequest").field("doc", doc).finish()
            }
            Message::Snapshot { doc, data, .. } => f
                .debug_struct("Snapshot")
                .field("doc", doc)
                .field("bytes", &data.len())
                .finish_non_exhaustive(),
            Message::Presence {
                client, seq, state, ..
            } => f
                .debug_struct("Presence")
                .field("client", client)
                .field("seq", seq)
                .field("left", &state.is_none())
                .finish_non_exhaustive(),
        }
    }
}

const TAG_HELLO: u8 = 1;
const TAG_UPDATES: u8 = 2;
const TAG_SNAPSHOT_REQUEST: u8 = 3;
const TAG_SNAPSHOT: u8 = 4;
const TAG_PRESENCE: u8 = 5;

impl Message {
    /// A `Hello` that does not number itself or acknowledge anything (`seq`
    /// 0, `ack` `None`): its versions are the whole truth.
    pub fn hello(client: ClientId, versions: Vec<(DocKey, VersionVector)>) -> Self {
        Message::Hello {
            protocol: PROTOCOL_VERSION,
            client,
            versions,
            seq: 0,
            ack: None,
        }
    }

    /// The document this message is about (`None` for `Hello`).
    pub fn doc(&self) -> Option<&DocKey> {
        match self {
            Message::Hello { .. } | Message::Presence { .. } => None,
            Message::Updates { doc, .. }
            | Message::SnapshotRequest { doc }
            | Message::Snapshot { doc, .. } => Some(doc),
        }
    }

    /// About how many bytes [`encode`](Self::encode) produces, without encoding
    /// (for flow control, [`crate::Transport::backlog`]).
    pub(crate) fn approx_len(&self) -> usize {
        match self {
            Message::Updates { data, .. } | Message::Snapshot { data, .. } => data.len() + 64,
            Message::Presence { state, .. } => state.as_ref().map_or(0, Vec::len) + 64,
            Message::Hello { versions, .. } => 64 + 64 * versions.len(),
            Message::SnapshotRequest { .. } => 64,
        }
    }

    /// How many bytes [`encode`](Self::encode) produces, counted field by
    /// field without encoding the message (a `Hello` and our presence are
    /// checked against the link's limit on every send, #1056): what a
    /// transport compares with its limit
    /// ([`crate::Transport::max_message_size`]).
    pub fn encoded_len(&self) -> usize {
        match self {
            Message::Hello {
                protocol,
                client,
                versions,
                seq,
                ack,
            } => {
                1 + varint_len(u64::from(*protocol))
                    + bytes_len(client.as_str().len())
                    + varint_len(versions.len() as u64)
                    + versions
                        .iter()
                        .map(|(doc, vv)| {
                            bytes_len(doc.as_str().len()) + bytes_len(vv.encode().len())
                        })
                        .sum::<usize>()
                    + varint_len(*seq)
                    + varint_len(ack.map_or(0, |a| a.saturating_add(1)))
            }
            Message::Updates { doc, version, data } | Message::Snapshot { doc, version, data } => {
                1 + bytes_len(doc.as_str().len())
                    + bytes_len(version.encode().len())
                    + bytes_len(data.len())
            }
            Message::SnapshotRequest { doc } => 1 + bytes_len(doc.as_str().len()),
            Message::Presence {
                client,
                seq,
                ttl_ms,
                state,
            } => {
                1 + bytes_len(client.as_str().len())
                    + varint_len(*seq)
                    + varint_len(u64::from(*ttl_ms))
                    + 1
                    + state.as_ref().map_or(0, |s| bytes_len(s.len()))
            }
        }
    }

    /// Binary encoding: a tag byte, then the fields; strings and byte arrays are
    /// LEB128-length-prefixed, version vectors use Loro's encoding.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Vec::with_capacity(match self {
            Message::Updates { data, .. } | Message::Snapshot { data, .. } => data.len() + 64,
            _ => 64,
        });
        match self {
            Message::Hello {
                protocol,
                client,
                versions,
                seq,
                ack,
            } => {
                w.push(TAG_HELLO);
                put_varint(&mut w, u64::from(*protocol));
                put_bytes(&mut w, client.as_str().as_bytes());
                put_varint(&mut w, versions.len() as u64);
                for (doc, vv) in versions {
                    put_bytes(&mut w, doc.as_str().as_bytes());
                    put_bytes(&mut w, &vv.encode());
                }
                // Appended fields; `ack` is 0 for `None`, else `ack + 1`.
                put_varint(&mut w, *seq);
                put_varint(&mut w, ack.map_or(0, |a| a.saturating_add(1)));
            }
            Message::Updates { doc, version, data } | Message::Snapshot { doc, version, data } => {
                w.push(if matches!(self, Message::Updates { .. }) {
                    TAG_UPDATES
                } else {
                    TAG_SNAPSHOT
                });
                put_bytes(&mut w, doc.as_str().as_bytes());
                put_bytes(&mut w, &version.encode());
                put_bytes(&mut w, data);
            }
            Message::SnapshotRequest { doc } => {
                w.push(TAG_SNAPSHOT_REQUEST);
                put_bytes(&mut w, doc.as_str().as_bytes());
            }
            Message::Presence {
                client,
                seq,
                ttl_ms,
                state,
            } => {
                w.push(TAG_PRESENCE);
                put_bytes(&mut w, client.as_str().as_bytes());
                put_varint(&mut w, *seq);
                put_varint(&mut w, u64::from(*ttl_ms));
                match state {
                    Some(s) => {
                        w.push(1);
                        put_bytes(&mut w, s);
                    }
                    None => w.push(0),
                }
            }
        }
        w
    }

    /// The message with its update in blocks small enough to import over
    /// several frames ([`crate::SessionConfig::import_budget`]). For a link's
    /// own thread: a large one takes about as long as decoding it. A snapshot
    /// becomes such an update if the document `has` something already (or did
    /// when the link last heard of it: nothing is left out because of that).
    #[must_use]
    pub fn in_small_blocks(self, has: impl Fn(&DocKey) -> Option<VersionVector>) -> Self {
        match self {
            Message::Snapshot { doc, version, data } => {
                let known = has(&doc).filter(|known| !known.is_empty());
                match known.and_then(|known| bae_model::snapshot_as_update(&data, &known)) {
                    Some(data) => Message::Updates { doc, version, data },
                    None => Message::Snapshot { doc, version, data },
                }
            }
            Message::Updates { doc, version, data } => Message::Updates {
                doc,
                version,
                data: bae_model::small_blocks(data),
            },
            other => other,
        }
    }

    /// Decode one message. Bytes after the known fields are ignored, so later
    /// protocol versions can append fields. An unknown tag is
    /// [`SyncError::UnknownMessage`], which receivers should skip.
    pub fn decode(bytes: &[u8]) -> Result<Self, SyncError> {
        let mut r = Reader { bytes, pos: 0 };
        let tag = r.u8()?;
        Ok(match tag {
            TAG_HELLO => {
                let protocol = u32::try_from(r.varint()?)
                    .map_err(|_| SyncError::Decode("protocol version out of range".into()))?;
                let client = ClientId::new(r.str()?)?;
                let n = r.varint()?;
                let mut versions = Vec::with_capacity(n.min(1024) as usize);
                for _ in 0..n {
                    let doc = DocKey::parse(r.str()?)?;
                    versions.push((doc, r.vv()?));
                }
                // Not sent by older peers.
                let (seq, ack) = if r.at_end() {
                    (0, None)
                } else {
                    (r.varint()?, r.varint()?.checked_sub(1))
                };
                Message::Hello {
                    protocol,
                    client,
                    versions,
                    seq,
                    ack,
                }
            }
            TAG_UPDATES | TAG_SNAPSHOT => {
                let doc = DocKey::parse(r.str()?)?;
                let version = r.vv()?;
                let data = r.bytes()?.to_vec();
                if tag == TAG_UPDATES {
                    Message::Updates { doc, version, data }
                } else {
                    Message::Snapshot { doc, version, data }
                }
            }
            TAG_SNAPSHOT_REQUEST => Message::SnapshotRequest {
                doc: DocKey::parse(r.str()?)?,
            },
            TAG_PRESENCE => {
                let client = ClientId::new(r.str()?)?;
                let seq = r.varint()?;
                let ttl_ms = u32::try_from(r.varint()?)
                    .map_err(|_| SyncError::Decode("presence ttl out of range".into()))?;
                let state = match r.u8()? {
                    0 => None,
                    1 => Some(r.bytes()?.to_vec()),
                    _ => return Err(SyncError::Decode("bad presence flag".into())),
                };
                Message::Presence {
                    client,
                    seq,
                    ttl_ms,
                    state,
                }
            }
            other => return Err(SyncError::UnknownMessage(other)),
        })
    }
}

pub(crate) fn put_varint(w: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            w.push(byte);
            return;
        }
        w.push(byte | 0x80);
    }
}

fn put_bytes(w: &mut Vec<u8>, b: &[u8]) {
    put_varint(w, b.len() as u64);
    w.extend_from_slice(b);
}

/// Encoded size of a byte string of `len` bytes ([`put_bytes`]).
fn bytes_len(len: usize) -> usize {
    varint_len(len as u64) + len
}

/// Encoded size of a LEB128 varint ([`put_varint`]).
fn varint_len(v: u64) -> usize {
    let mut n = 1;
    let mut v = v >> 7;
    while v != 0 {
        n += 1;
        v >>= 7;
    }
    n
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn u8(&mut self) -> Result<u8, SyncError> {
        let b = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| SyncError::Decode("unexpected end of message".into()))?;
        self.pos += 1;
        Ok(b)
    }

    fn varint(&mut self) -> Result<u64, SyncError> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(SyncError::Decode("varint too long".into()))
    }

    fn bytes(&mut self) -> Result<&'a [u8], SyncError> {
        let len = self.varint()?;
        let end = usize::try_from(len)
            .ok()
            .and_then(|l| self.pos.checked_add(l))
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| SyncError::Decode("length exceeds message".into()))?;
        let b = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(b)
    }

    fn str(&mut self) -> Result<&'a str, SyncError> {
        std::str::from_utf8(self.bytes()?).map_err(|_| SyncError::Decode("invalid UTF-8".into()))
    }

    fn vv(&mut self) -> Result<VersionVector, SyncError> {
        VersionVector::decode(self.bytes()?)
            .map_err(|e| SyncError::Decode(format!("version vector: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::loro::LoroDoc;

    fn vv_with_ops() -> VersionVector {
        let doc = LoroDoc::new();
        doc.get_map("m").insert("k", 1).unwrap();
        doc.commit();
        doc.oplog_vv()
    }

    #[test]
    fn doc_keys() {
        assert_eq!(
            DocKey::parse("anim/shot010").unwrap().as_str(),
            "anim/shot010"
        );
        assert_eq!(DocKey::parse("@history").unwrap(), DocKey::History);
        assert!(DocKey::parse("@other").is_err());
        assert!(DocKey::parse("../x").is_err());
        let b = DocKey::parse("@branch/0193ab/anim/shot010").unwrap();
        assert_eq!(b.as_str(), "@branch/0193ab/anim/shot010");
        let (line, sublayer) = b.line_sublayer().unwrap();
        assert_eq!(line, Line::Branch(BranchId::parse("0193ab").unwrap()));
        assert_eq!(sublayer.as_str(), "anim/shot010");
        for bad in [
            "@branch/",
            "@branch/x",
            "@branch//root",
            "@branch/a.b/root",
            "@branch/x/a b",
        ] {
            assert!(DocKey::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn round_trip() {
        let vv = vv_with_ops();
        let msgs = [
            Message::hello(
                ClientId::new("alice").unwrap(),
                vec![
                    (DocKey::parse("root").unwrap(), vv.clone()),
                    (DocKey::History, VersionVector::new()),
                ],
            ),
            Message::Hello {
                protocol: PROTOCOL_VERSION,
                client: ClientId::new("hub").unwrap(),
                versions: vec![(DocKey::parse("root").unwrap(), vv.clone())],
                seq: 7,
                ack: Some(0),
            },
            Message::Hello {
                protocol: PROTOCOL_VERSION,
                client: ClientId::new("hub").unwrap(),
                versions: vec![],
                seq: 300,
                ack: Some(299),
            },
            Message::Updates {
                doc: DocKey::parse("anim/shot010").unwrap(),
                version: vv.clone(),
                data: vec![1, 2, 3],
            },
            Message::SnapshotRequest {
                doc: DocKey::History,
            },
            Message::Snapshot {
                doc: DocKey::parse("root").unwrap(),
                version: vv.clone(),
                data: vec![0; 300],
            },
            Message::Updates {
                doc: DocKey::parse("root").unwrap(),
                version: vv,
                data: vec![7; 20_000],
            },
            Message::Presence {
                client: ClientId::new("bob").unwrap(),
                seq: 300,
                ttl_ms: 20_000,
                state: Some(br#"{"name":"Bob"}"#.to_vec()),
            },
            Message::Presence {
                client: ClientId::new("bob").unwrap(),
                seq: 301,
                ttl_ms: 20_000,
                state: None,
            },
        ];
        for m in msgs {
            let bytes = m.encode();
            assert_eq!(Message::decode(&bytes).unwrap(), m);
            assert_eq!(m.encoded_len(), bytes.len(), "{m:?}");
            // Appended fields from a newer protocol version are ignored.
            let mut longer = bytes.clone();
            longer.extend_from_slice(&[9, 9, 9]);
            assert_eq!(Message::decode(&longer).unwrap(), m);
            // Every truncation is an error, never a panic; a `Hello` cut
            // before `seq` and `ack` is one from an older peer.
            for cut in 0..bytes.len() {
                match Message::decode(&bytes[..cut]) {
                    Err(_) => {}
                    Ok(Message::Hello {
                        protocol,
                        client,
                        versions,
                        seq: 0,
                        ack: None,
                    }) => {
                        let Message::Hello { seq, ack, .. } = &m else {
                            unreachable!()
                        };
                        let mut tail = Vec::new();
                        put_varint(&mut tail, *seq);
                        put_varint(&mut tail, ack.map_or(0, |a| a + 1));
                        assert_eq!(cut, bytes.len() - tail.len());
                        let old = Message::Hello {
                            protocol,
                            client,
                            versions,
                            seq: *seq,
                            ack: *ack,
                        };
                        assert_eq!(old, m);
                    }
                    Ok(other) => panic!("cut at {cut}: {other:?}"),
                }
            }
        }
        assert!(matches!(
            Message::decode(&[200, 1, 2]),
            Err(SyncError::UnknownMessage(200))
        ));
    }
}

//! Presence (`docs/spec/sync.md` §6): who is online, what they selected, where
//! their playhead is, which workspace they use, and advisory "I am editing this"
//! locks. Ephemeral: never stored in a document's history.

use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bae_model::{AuthorId, PrimPath, Time};
use serde::{Deserialize, Serialize};

use crate::branch::BranchId;
use crate::client::ClientId;
use crate::protocol::Message;

/// What one client shows the others. Unknown fields from newer versions are kept
/// in `extra` and passed on unchanged.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PresenceState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<AuthorId>,
    /// Display name.
    #[serde(default)]
    pub name: String,
    /// sRGB display color.
    #[serde(default)]
    pub color: [u8; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selection: Vec<PrimPath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playhead: Option<Playhead>,
    /// Workspace in use, e.g. `motion`, `storyboard`, `edit`, `review`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// Advisory locks: prims this user says they are working on: the comp,
    /// and the prims of [`PresenceState::editing_props`]. Others get a hint,
    /// nobody is blocked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editing: Vec<PrimPath>,
    /// The properties this user is changing right now (dragging a value or
    /// a layer, typing a value) or changed a few seconds ago; empty once they
    /// stop. Others mark them and are told once when they start changing one
    /// too; nobody is blocked. Clients from before this field keep it in
    /// `extra`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editing_props: Vec<PropertyRef>,
    /// Comps open in this user's viewer and Timeline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<PrimPath>,
    /// The property being edited, or the last one this user changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<PropertyRef>,
    /// The panel in front (the app's panel kind, e.g. `effect_controls`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    /// The branch this user works on (`None`: the main line); where they
    /// are only makes sense on the same line (`docs/spec/sync.md` §5.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<BranchId>,
    /// Where this user's mouse pointer is: over a comp in their viewer
    /// (`None`: elsewhere, or they keep it to themselves). Clients from
    /// before this field keep it in `extra`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<PointerPos>,
    /// Agents working in this user's app (MCP) and where their pointers
    /// are. Clients from before this field keep it in `extra`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentPresence>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// A property: the prim and the attribute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyRef {
    pub path: PrimPath,
    pub attr: String,
}

/// Where a pointer is (`docs/spec/sync.md` §6): over a comp in a viewer
/// (`comp` and `at`), on a row of a comp's Timeline at a time (`comp`,
/// `layer`, `time`, and `prim` and `attr` for a property's row), on a
/// property's row wherever it shows (`prim`, `attr`), or on a control of a
/// panel (`panel`, the panel kind, and `control`, the control's accessible
/// name). Every field is
/// optional, so a client reads what it knows of a newer one's and ignores
/// the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointerPos {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comp: Option<PrimPath>,
    /// Comp pixels from the comp's top left corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<PrimPath>,
    /// A property's row (a prim and its attribute): in the Timeline with
    /// `comp` and `time`, or in Properties or Effect Controls alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prim: Option<PrimPath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    /// What its owner does there, in a few words ("Change Position").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
}

/// An agent working in a user's app, as the others see it: its name, color
/// and pointer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentPresence {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: [u8; 3],
    #[serde(default)]
    pub pointer: PointerPos,
}

/// Playhead position: which comp, what time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playhead {
    pub comp: PrimPath,
    pub time: Time,
}

/// Another client's presence.
#[derive(Clone, Debug, PartialEq)]
pub struct PeerPresence {
    pub client: ClientId,
    pub state: PresenceState,
}

impl PeerPresence {
    /// Whether this peer declared it is editing `path`, one of its ancestors or
    /// one of its descendants.
    pub fn is_editing(&self, path: &PrimPath) -> bool {
        self.state
            .editing
            .iter()
            .any(|e| e.is_prefix_of(path) || path.is_prefix_of(e))
    }

    /// Whether this peer is changing `attr` of `path` right now
    /// ([`PresenceState::editing_props`]).
    pub fn is_editing_prop(&self, path: &PrimPath, attr: &str) -> bool {
        self.state
            .editing_props
            .iter()
            .any(|p| p.path == *path && p.attr == attr)
    }
}

#[derive(Debug)]
struct Entry {
    seq: u64,
    ttl: Duration,
    /// Local time of the last update (liveness never depends on other clocks).
    seen: Instant,
    /// `None`: the client said it left (kept until the TTL so a late, older
    /// heartbeat cannot bring it back).
    state: Option<PresenceState>,
    raw: Message,
}

/// Newest presence per client, expired by the receiver's own clock.
#[derive(Debug, Default)]
pub(crate) struct PresenceTable {
    entries: BTreeMap<ClientId, Entry>,
}

impl PresenceTable {
    /// Apply a `Presence` message. `None`: stale or malformed, ignored.
    /// `Some(changed)`: accepted (forward it); `changed` if what peers see changed
    /// (a heartbeat with the same state only refreshes liveness).
    pub fn apply(&mut self, msg: &Message, now: Instant) -> Option<bool> {
        let Message::Presence {
            client,
            seq,
            ttl_ms,
            state,
        } = msg
        else {
            return None;
        };
        if self.entries.get(client).is_some_and(|e| e.seq >= *seq) {
            return None;
        }
        let parsed = match state {
            Some(bytes) => Some(serde_json::from_slice::<PresenceState>(bytes).ok()?),
            None => None,
        };
        let changed = self.entries.get(client).is_none_or(|e| e.state != parsed);
        self.entries.insert(
            client.clone(),
            Entry {
                seq: *seq,
                ttl: Duration::from_millis(u64::from(*ttl_ms)),
                seen: now,
                state: parsed,
                raw: msg.clone(),
            },
        );
        Some(changed)
    }

    /// A "left" message for `client`, newer than anything it sent, if it is
    /// currently shown as online (the relay sends it when a connection drops).
    pub fn leave(&mut self, client: &ClientId, now: Instant) -> Option<Message> {
        let e = self.entries.get(client)?;
        e.state.as_ref()?;
        let msg = Message::Presence {
            client: client.clone(),
            seq: e.seq + 1,
            ttl_ms: u32::try_from(e.ttl.as_millis()).unwrap_or(u32::MAX),
            state: None,
        };
        self.apply(&msg, now);
        Some(msg)
    }

    /// Drop clients not heard from within their TTL; true if a visible one went.
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut changed = false;
        self.entries.retain(|_, e| {
            let alive = now.saturating_duration_since(e.seen) <= e.ttl;
            changed |= !alive && e.state.is_some();
            alive
        });
        changed
    }

    pub fn peers(&self) -> Vec<PeerPresence> {
        self.entries
            .iter()
            .filter_map(|(client, e)| {
                Some(PeerPresence {
                    client: client.clone(),
                    state: e.state.clone()?,
                })
            })
            .collect()
    }

    /// Latest message per client (including "left"), to forward to newcomers.
    pub fn raw(&self) -> impl Iterator<Item = (&ClientId, &Message)> {
        self.entries.iter().map(|(c, e)| (c, &e.raw))
    }
}

/// First sequence number of a session: wall-clock milliseconds, so a restarted
/// client's updates supersede what it sent before the restart.
pub(crate) fn initial_seq() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

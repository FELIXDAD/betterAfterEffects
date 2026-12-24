//! BAE patch: every map of a document as it is stored, for one that reads them all (opening a
//! project). Asking the document for each looks it up by its name, makes the IDs of all it is
//! in, and keeps what it decoded.

use std::borrow::Cow;

use bytes::Bytes;
use loro_common::{
    mergeable_map_path, ContainerType, Counter, LiveMaps, LoroError, LoroResult, PeerID, ID,
};

use crate::state::{container_store::ContainerWrapper, visit_map, PlainValue};
use crate::utils::kv_wrapper::KvWrapper;

/// Containers: the ID of each and its value, both encoded.
pub type Encoded = Vec<(Bytes, Bytes)>;

/// The containers of a document at one moment ([`crate::LoroDoc::stored_containers`]).
pub struct StoredContainers(pub(crate) KvWrapper);

impl std::fmt::Debug for StoredContainers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredContainers").finish_non_exhaustive()
    }
}

impl StoredContainers {
    /// Calls `f` with them all, `size` at a time, until it returns `false`.
    pub fn in_steps(&self, size: usize, f: impl FnMut(Encoded) -> bool) {
        self.0.scan_in_steps(size, f);
    }

    /// About how many bytes they take (compressed).
    pub fn size(&self) -> usize {
        self.0.size()
    }
}

/// Where a map is: in the map `base` (it has the ID of what made it) at the first `depth` keys
/// of `path`, outermost first.
#[derive(Debug)]
pub struct MapPlace<'a, const N: usize> {
    pub base: ID,
    pub path: [Cow<'a, str>; N],
    pub depth: usize,
}

/// What a stored map has at a key.
#[derive(Debug)]
pub enum StoredValue<'a> {
    Text(&'a str),
    /// A live map.
    Map,
    Other,
}

/// Calls `f` with each key of a stored map. (Loro writes each once. In bytes that somebody else
/// made it counts what the last of a key is, as when it reads them.) `Ok(None)` if it is another
/// container, or a map in none that something made, or deeper than `N` in one; an error if it
/// cannot be read or there is another kind of container or a list in it: read the document some
/// other way then.
pub fn read_map<'a, const N: usize>(
    key: &'a [u8],
    value: &'a [u8],
    mut f: impl FnMut(&'a str, StoredValue<'a>),
) -> LoroResult<Option<MapPlace<'a, N>>> {
    const ROOT: u8 = 0x80;
    let map = ContainerType::Map.to_u8();
    let Some(place) = (match key {
        // (`ContainerID::encode`)
        [kind, id @ ..] if *kind == map && id.len() == 12 => {
            let peer = PeerID::from_le_bytes(id[..8].try_into().unwrap());
            let counter = Counter::from_le_bytes(id[8..].try_into().unwrap());
            Some(MapPlace {
                base: ID::new(peer, counter),
                path: [const { Cow::Borrowed("") }; N],
                depth: 0,
            })
        }
        [kind, name @ ..] if *kind == map | ROOT => {
            let mut name = name;
            _ = leb128::read::unsigned(&mut name).map_err(|_| unreadable())?;
            let name = std::str::from_utf8(name).map_err(|_| unreadable())?;
            mergeable_map_path(name).map(|(peer, counter, path, depth)| MapPlace {
                base: ID::new(peer, counter),
                path,
                depth,
            })
        }
        _ => None,
    }) else {
        return Ok(None);
    };
    let payload = &value[ContainerWrapper::payload_offset(value)?..];
    if value[0] != map {
        return Err(unreadable());
    }
    let mut live = None;
    let all = visit_map(payload, |k, value| {
        let value = match value {
            PlainValue::Text(text) => StoredValue::Text(text),
            PlainValue::Bytes(b) if live.get_or_insert_with(|| LiveMaps::of(key)).has(k, b) => {
                StoredValue::Map
            }
            _ => StoredValue::Other,
        };
        f(k, value);
    })?;
    all.then_some(Some(place)).ok_or_else(unreadable)
}

fn unreadable() -> LoroError {
    LoroError::DecodeError("a stored map that is not read this way".into())
}

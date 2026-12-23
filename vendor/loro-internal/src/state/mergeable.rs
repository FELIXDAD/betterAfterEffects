//! Mergeable-container edge resolution on `DocState`.
//!
//! Mergeable child containers (created via `MapHandler::ensure_mergeable_*`) use deterministic
//! `ContainerID::Root` ids in a reserved namespace. The cid encodes `(parent, key, kind)`, while
//! the parent map's compact binary child ref is the single source of truth for whether that child
//! is currently active.
//!
//! The ref is intentionally stored as a specially constructed binary marker value. This keeps
//! user-editable strings from being reinterpreted as internal container topology, and lets the
//! resolver fail closed unless the ref's digest matches the exact `(parent, key, kind)` being
//! resolved.

use loro_common::{ContainerID, ContainerType, InternalString, LoroMapValue, LoroValue};

use crate::{container::idx::ContainerIdx, event::Index};

use super::{ContainerState, DocState};

/// BAE patch: what a mergeable child's ID says about its edge to its parent,
/// worked out once per container instead of for every ancestor of every op
/// (parsing the ID, two CRCs and a few allocations each time).
///
/// An entry depends only on the child's ID. A container index always stands
/// for the same ID (indices are never freed, see `SharedArena::rollback`), so
/// entries never go stale.
#[derive(Debug, Clone)]
pub(super) enum MergeableEdge {
    /// Not a mergeable ID: an ordinary child, resolved by its parent's state.
    Ordinary,
    /// A mergeable ID that no slot value activates: its kind is unknown, or
    /// its parent cannot be a mergeable parent.
    Inert,
    /// Active exactly while the map at `parent` holds `marker` at `key`.
    Active {
        parent: ContainerIdx,
        key: InternalString,
        marker: LoroValue,
    },
}

impl DocState {
    /// Resolve a child edge using the document-level logical edge model.
    ///
    /// Ordinary child containers use the materialized child index stored in their parent state.
    /// Mergeable children are resolved lazily from their deterministic cid plus the parent map's
    /// current binary child ref, so snapshot/update import does not need any eager mergeable-edge
    /// rebuild.
    ///
    /// `child_idx` is the index of `child_id`.
    pub(super) fn get_logical_child_index(
        &mut self,
        parent_idx: ContainerIdx,
        child_idx: ContainerIdx,
        child_id: &ContainerID,
    ) -> Option<Index> {
        // Normal IDs are never mergeable.
        if child_id.is_root() {
            if !self.mergeable_edges.contains_key(&child_idx) {
                match self.mergeable_edge(child_id) {
                    Some(edge) => {
                        self.mergeable_edges.insert(child_idx, edge);
                    }
                    // The encoded parent is not registered (cannot happen for a
                    // registered child): resolve without remembering.
                    None => {
                        let (parent_id, key, kind) = child_id.parse_mergeable()?;
                        return self
                            .resolve_mergeable_child_index(parent_idx, &parent_id, &key, kind);
                    }
                }
            }
            let found = match &self.mergeable_edges[&child_idx] {
                MergeableEdge::Ordinary => None,
                MergeableEdge::Inert => Some(None),
                MergeableEdge::Active {
                    parent,
                    key,
                    marker,
                } => {
                    // The same answers as `resolve_mergeable_child_index`: the parent
                    // must be the map the ID encodes (one index per ID), holding this
                    // exact marker, which `mergeable_edge` checked is a valid one.
                    if *parent != parent_idx || parent_idx.get_type() != ContainerType::Map {
                        Some(None)
                    } else {
                        let key = key.clone();
                        let marker = marker.clone();
                        let active = self.store.map_get(parent_idx, &key) == Some(marker);
                        Some(active.then_some(Index::Key(key)))
                    }
                }
            };
            if let Some(found) = found {
                #[cfg(debug_assertions)]
                {
                    let (parent_id, key, kind) = child_id.parse_mergeable().unwrap();
                    let slow =
                        self.resolve_mergeable_child_index(parent_idx, &parent_id, &key, kind);
                    assert_eq!(found, slow, "mergeable edge memo of {child_id}");
                }
                return found;
            }
        }

        self.store
            .get_container_mut(parent_idx)
            .and_then(|parent_state| parent_state.get_child_index(child_id))
    }

    pub(super) fn contains_logical_child(
        &mut self,
        parent_idx: ContainerIdx,
        child_idx: ContainerIdx,
        child_id: &ContainerID,
    ) -> bool {
        self.get_logical_child_index(parent_idx, child_idx, child_id)
            .is_some()
    }

    /// `None` when the ID encodes a parent the arena does not know.
    fn mergeable_edge(&self, child_id: &ContainerID) -> Option<MergeableEdge> {
        let Some((parent_id, key, kind)) = child_id.parse_mergeable() else {
            return Some(MergeableEdge::Ordinary);
        };
        // `parse_mergeable_marker` accepts a value only if it is this marker and
        // the marker is valid: the kind is known and the parent can be a
        // mergeable parent. The second holds for every ID that parses, since
        // the ID's payload is the parent's plus one key (see `new_mergeable`).
        if matches!(kind, ContainerType::Unknown(_)) {
            return Some(MergeableEdge::Inert);
        }
        let marker = loro_common::mergeable_marker(&parent_id, &key, kind);
        debug_assert_eq!(
            loro_common::parse_mergeable_marker(&parent_id, &key, &marker),
            Some(kind)
        );
        let parent = self.arena.id_to_idx(&parent_id)?;
        Some(MergeableEdge::Active {
            parent,
            key: key.as_str().into(),
            marker,
        })
    }

    fn resolve_mergeable_child_index(
        &mut self,
        parent_idx: ContainerIdx,
        encoded_parent_id: &ContainerID,
        key: &str,
        kind: ContainerType,
    ) -> Option<Index> {
        if parent_idx.get_type() != ContainerType::Map {
            return None;
        }

        let actual_parent_id = self.arena.idx_to_id(parent_idx)?;
        if &actual_parent_id != encoded_parent_id {
            return None;
        }

        let value = self.store.map_get(parent_idx, key)?;
        if loro_common::parse_mergeable_marker(&actual_parent_id, key, &value) == Some(kind) {
            Some(Index::Key(key.into()))
        } else {
            None
        }
    }

    /// Derive `(key, cid)` pairs for the active mergeable children of a map directly from its
    /// current value table.
    ///
    /// This is used by deep-value and alive-container walks. It mirrors regular map semantics:
    /// the current value at a key determines which child is visible. For mergeable children, that
    /// value is a compact binary child ref rather than `LoroValue::Container`.
    pub(super) fn mergeable_children_from_value(
        &self,
        parent_id: &ContainerID,
        map_value: &LoroMapValue,
    ) -> Vec<(InternalString, ContainerID)> {
        let mut ans = Vec::new();
        for (key, value) in map_value.iter() {
            if let Some(kind) = loro_common::parse_mergeable_marker(parent_id, key, value) {
                let key_istr: InternalString = key.as_str().into();
                let cid = ContainerID::new_mergeable(parent_id, key, kind);
                ans.push((key_istr, cid));
            }
        }
        ans
    }
}

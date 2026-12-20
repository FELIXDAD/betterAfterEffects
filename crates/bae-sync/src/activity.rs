//! The project's activity (Window ▸ Collaborate ▸ Activity, spec 5.8):
//! every edit in the histories of the stage's sublayers, who made it and
//! when, newest first. Nothing is sent for it: every commit carries its
//! author (`Stage::transact`'s message) and time, whether made here, synced
//! from others as they edit, or merged after working offline.
//!
//! [`Activity::update`] reads what is new since the last call (a span of
//! each peer's ops per sublayer); [`Activity::entries`] lists it, a run of
//! edits of one property by one person (a drag) as one entry.

use std::collections::BTreeMap;

use bae_model::loro::{
    Counter, ID, IdSpan, Lamport, LoroDoc, LoroValue, PeerID, TreeID, TreeParentId,
    ValueOrContainer, VersionVector,
};
use bae_model::{AuthorId, PrimPath, Stage, SublayerId};

use crate::conflicts::Element;
use crate::ops::{Target, Walker};

/// Edits of one property by one person this close together (seconds) are
/// one entry, with nobody else's in between.
const RUN_GAP: i64 = 120;
const TREE: &str = "prims";

/// What one edit touched.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Touch {
    Attr {
        node: TreeID,
        attr: String,
        key: bool,
    },
    Created {
        node: TreeID,
        parent: Option<TreeID>,
    },
    Deleted(TreeID),
    Moved(TreeID),
    Other(TreeID),
}

/// One commit of one sublayer.
#[derive(Clone, Debug)]
struct Commit {
    sublayer: SublayerId,
    id: ID,
    end: Counter,
    lamport: Lamport,
    at: i64,
    author: Option<AuthorId>,
    label: Option<String>,
    what: What,
}

/// What an entry did (one edit, or a run of them on one property).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// One property of one prim: its value, expression or keyframes
    /// (`keyframes`: only keyframes).
    Changed {
        node: TreeID,
        attr: String,
        keyframes: bool,
    },
    /// Several properties of one prim.
    ChangedSeveral {
        node: TreeID,
        attrs: Vec<String>,
    },
    /// A prim made (`more`: others made with it, not below it).
    Created {
        node: TreeID,
        more: usize,
    },
    /// A prim deleted, with everything below it.
    Deleted {
        node: TreeID,
        more: usize,
    },
    Moved {
        node: TreeID,
    },
    /// Anything else on one prim (its name, type, references), or edits of
    /// several prims (`more`: the others).
    Edited {
        node: TreeID,
        more: usize,
    },
}

impl What {
    /// The prim the entry is about.
    pub fn node(&self) -> TreeID {
        match self {
            What::Changed { node, .. }
            | What::ChangedSeveral { node, .. }
            | What::Created { node, .. }
            | What::Deleted { node, .. }
            | What::Moved { node }
            | What::Edited { node, .. } => *node,
        }
    }
}

/// One line of the activity: one edit, or a run of edits of one property by
/// one person.
#[derive(Clone, Debug)]
pub struct Entry {
    pub sublayer: SublayerId,
    /// `None`: the commit names nobody (an older build, or bookkeeping).
    pub author: Option<AuthorId>,
    /// Unix seconds of the first and the last edit.
    pub first_at: i64,
    pub last_at: i64,
    /// The commit label of the last edit (the command's title).
    pub label: Option<String>,
    pub what: What,
    /// How many edits (commits) the entry holds.
    pub edits: usize,
    /// The ops of its edits: `(peer, start, end)`, in order.
    pub spans: Vec<(PeerID, Counter, Counter)>,
    /// The first edit's op and Lamport time: what was before it.
    pub first: (ID, Lamport),
}

/// The activity of a stage's sublayers, read as their histories grow.
#[derive(Debug, Default)]
pub struct Activity {
    seen: BTreeMap<SublayerId, VersionVector>,
    commits: Vec<Commit>,
    sorted: bool,
}

impl Activity {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read the edits of `stage`'s sublayers made since the last call.
    /// Returns whether there are new ones. A sublayer whose history is not
    /// the one read before (another project or line) is read again.
    pub fn update(&mut self, stage: &Stage) -> bool {
        let stack = stage.layer_stack();
        let before = self.commits.len();
        let gone = self.seen.keys().any(|id| !stack.contains(id));
        if gone {
            self.seen.retain(|id, _| stack.contains(id));
            self.commits.retain(|c| stack.contains(&c.sublayer));
        }
        let mut changed = gone;
        for id in stack {
            let doc = stage.sublayer(id).expect("in stack").doc();
            let now = doc.oplog_vv();
            let seen = self.seen.entry(id.clone()).or_default();
            if !now.includes_vv(seen) {
                *seen = VersionVector::new();
                self.commits.retain(|c| c.sublayer != *id);
                changed = true;
            }
            let spans: Vec<IdSpan> = now.sub_iter(seen).collect();
            if spans.is_empty() {
                continue;
            }
            let mut walker = Walker::new(doc);
            for span in spans {
                read_span(doc, id, span, &mut walker, &mut self.commits);
            }
            *seen = now;
        }
        if self.commits.len() != before {
            self.sorted = false;
            changed = true;
        }
        changed
    }

    /// Every entry, newest first.
    pub fn entries(&mut self) -> Vec<Entry> {
        if !self.sorted {
            self.commits.sort_by_key(|c| (c.at, c.lamport, c.id));
            self.sorted = true;
        }
        let mut out: Vec<Entry> = Vec::new();
        for c in &self.commits {
            let span = (c.id.peer, c.id.counter, c.end);
            if let Some(last) = out.last_mut()
                && same_run(last, c)
            {
                last.last_at = c.at;
                last.label.clone_from(&c.label);
                last.edits += 1;
                last.spans.push(span);
                if let (
                    What::Changed { keyframes, .. },
                    What::Changed {
                        keyframes: also, ..
                    },
                ) = (&mut last.what, &c.what)
                {
                    *keyframes &= also;
                }
                continue;
            }
            out.push(Entry {
                sublayer: c.sublayer.clone(),
                author: c.author.clone(),
                first_at: c.at,
                last_at: c.at,
                label: c.label.clone(),
                what: c.what.clone(),
                edits: 1,
                spans: vec![span],
                first: (c.id, c.lamport),
            });
        }
        out.reverse();
        out
    }
}

/// Whether commit `c` continues entry `e`: the same person, sublayer and
/// property, soon after.
fn same_run(e: &Entry, c: &Commit) -> bool {
    let (
        What::Changed {
            node: a, attr: x, ..
        },
        What::Changed {
            node: b, attr: y, ..
        },
    ) = (&e.what, &c.what)
    else {
        return false;
    };
    // Going back is an entry of its own, never part of a drag.
    !is_going_back(e.label.as_deref())
        && !is_going_back(c.label.as_deref())
        && e.sublayer == c.sublayer
        && e.author == c.author
        && a == b
        && x == y
        && c.at - e.last_at <= RUN_GAP
}

/// Read the commits in `span` of `doc` (sublayer `id`).
fn read_span(
    doc: &LoroDoc,
    id: &SublayerId,
    span: IdSpan,
    walker: &mut Walker<'_>,
    out: &mut Vec<Commit>,
) {
    let peer = span.peer;
    let mut at = span.counter.start;
    while at < span.counter.end {
        let Some(change) = doc.get_change(ID::new(peer, at)) else {
            return;
        };
        let start = change.id.counter;
        let end = start + Counter::try_from(change.len).unwrap_or(1);
        let mut touches = Vec::new();
        let mut rollback = false;
        let mut author = None;
        walker.walk(IdSpan::new(peer, start.max(at), end), |op| {
            rollback |= op.rollback;
            if author.is_none() {
                author = op.author.cloned();
            }
            let touch = match op.target {
                Target::Create(node, parent) => Touch::Created { node, parent },
                Target::Delete(node) => Touch::Deleted(node),
                Target::Move(node) => Touch::Moved(node),
                Target::Element {
                    node,
                    attr,
                    element,
                    ..
                } => Touch::Attr {
                    node,
                    attr: attr.to_owned(),
                    key: matches!(element, Element::Keyframe(_)),
                },
                Target::Other(node) => Touch::Other(node),
                Target::Bookkeeping(_) => return,
            };
            if !touches.contains(&touch) {
                touches.push(touch);
            }
        });
        at = end.max(at + 1);
        if rollback {
            continue;
        }
        let Some(what) = what_of(&touches) else {
            continue;
        };
        let label = change
            .message
            .as_deref()
            .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
            .and_then(|v| v.get("label")?.as_str().map(str::to_owned));
        out.push(Commit {
            sublayer: id.clone(),
            id: ID::new(peer, start),
            end,
            lamport: change.lamport,
            at: change.timestamp,
            author,
            label,
            what,
        });
    }
}

/// What one commit's touches amount to; `None` for none.
fn what_of(touches: &[Touch]) -> Option<What> {
    let created: Vec<(TreeID, Option<TreeID>)> = touches
        .iter()
        .filter_map(|t| match t {
            Touch::Created { node, parent } => Some((*node, *parent)),
            _ => None,
        })
        .collect();
    let top: Vec<TreeID> = created
        .iter()
        .filter(|(_, p)| !p.is_some_and(|p| created.iter().any(|(n, _)| *n == p)))
        .map(|(n, _)| *n)
        .collect();
    if let Some(&node) = top.first() {
        return Some(What::Created {
            node,
            more: top.len() - 1,
        });
    }
    let deleted: Vec<TreeID> = touches
        .iter()
        .filter_map(|t| match t {
            Touch::Deleted(n) => Some(*n),
            _ => None,
        })
        .collect();
    if let Some(&node) = deleted.first() {
        return Some(What::Deleted {
            node,
            more: deleted.len() - 1,
        });
    }
    let mut nodes: Vec<TreeID> = Vec::new();
    let mut attrs: Vec<(&str, bool)> = Vec::new();
    for t in touches {
        let node = match t {
            Touch::Attr { node, attr, key } => {
                if !attrs.iter().any(|(a, _)| a == attr) {
                    attrs.push((attr, *key));
                } else if !key {
                    attrs.iter_mut().find(|(a, _)| a == attr).expect("listed").1 = false;
                }
                *node
            }
            Touch::Moved(n) | Touch::Other(n) => *n,
            Touch::Created { .. } | Touch::Deleted(_) => continue,
        };
        if !nodes.contains(&node) {
            nodes.push(node);
        }
    }
    let &node = nodes.first()?;
    // Setting a property the first time also makes its map under the
    // prim: still only that property.
    let attr_nodes: Vec<TreeID> = touches
        .iter()
        .filter_map(|t| match t {
            Touch::Attr { node, .. } => Some(*node),
            _ => None,
        })
        .collect();
    let only_attrs = !attrs.is_empty()
        && touches.iter().all(|t| match t {
            Touch::Attr { .. } => true,
            Touch::Other(n) => attr_nodes.contains(n),
            _ => false,
        });
    Some(match (nodes.len(), only_attrs, attrs.as_slice()) {
        (1, true, [(attr, keyframes)]) => What::Changed {
            node,
            attr: (*attr).to_owned(),
            keyframes: *keyframes,
        },
        (1, true, _) => What::ChangedSeveral {
            node,
            attrs: attrs.iter().map(|(a, _)| (*a).to_owned()).collect(),
        },
        (1, false, _) if touches.iter().any(|t| matches!(t, Touch::Moved(_))) => {
            What::Moved { node }
        }
        (n, ..) => What::Edited { node, more: n - 1 },
    })
}

/// A prim of a sublayer as an entry names it: where it is now, else (it was
/// deleted) the name and type it was stored with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeInfo {
    /// Its path now; `None` once deleted.
    pub path: Option<PrimPath>,
    /// Its stored name (a layer's or effect's `name` value when it has one).
    pub name: String,
    /// Its prim type (`Comp`, `Layer`, `Effect`, …), if stored.
    pub kind: Option<String>,
}

/// [`NodeInfo`] of `node` in `stage`'s sublayer `sublayer`.
pub fn node_info(stage: &Stage, sublayer: &SublayerId, node: TreeID) -> Option<NodeInfo> {
    let layer = stage.sublayer(sublayer)?;
    let tree = layer.doc().get_tree(TREE);
    let path = layer.node_path(node).cloned();
    let meta = tree.get_meta(node).ok()?;
    let text = |v: Option<ValueOrContainer>| match v {
        Some(ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
        _ => None,
    };
    let shown = match meta.get("attrs") {
        Some(ValueOrContainer::Container(bae_model::loro::Container::Map(attrs))) => {
            match attrs.get_deep_value() {
                LoroValue::Map(m) => match m.get("name") {
                    Some(LoroValue::Map(a)) => match a.get("value") {
                        Some(LoroValue::String(s)) if !s.is_empty() => Some(s.to_string()),
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    };
    let name = shown
        .or_else(|| text(meta.get("name")))
        .or_else(|| path.as_ref().map(|p| p.name().to_owned()))?;
    Some(NodeInfo {
        path,
        name,
        kind: text(meta.get("type")),
    })
}

/// Whether `node` is in the tree of `stage`'s sublayer (not deleted).
pub fn is_live(stage: &Stage, sublayer: &SublayerId, node: TreeID) -> bool {
    stage.sublayer(sublayer).is_some_and(|l| {
        !matches!(
            l.doc().get_tree(TREE).parent(node),
            None | Some(TreeParentId::Deleted | TreeParentId::Unexist)
        )
    })
}

mod rollback;
pub use rollback::{
    GO_BACK_LABEL, UNDO_ONE_LABEL, can_undo_one, go_back, is_going_back, overwritten,
    rollback_version, undo_one,
};

#[cfg(test)]
mod tests;

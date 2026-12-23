//! Branches (`docs/spec/sync.md` §5.7): lines of work forked from a version
//! of another line, each a full set of sublayer documents that share the
//! history before the fork, so merging is a Loro import.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::SyncError;

/// Identifies a branch: a time-ordered UUID (v7) in hex, like checkpoints.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BranchId(String);

impl BranchId {
    pub(crate) fn new() -> Self {
        BranchId(uuid::Uuid::now_v7().simple().to_string())
    }

    /// 1–64 ASCII letters, digits, `_` or `-` (what [`BranchId::new`] makes,
    /// and safe as a directory name).
    pub fn parse(s: &str) -> Result<Self, SyncError> {
        let ok = (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if ok {
            Ok(BranchId(s.to_owned()))
        } else {
            Err(SyncError::InvalidDocKey(s.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for BranchId {
    type Error = SyncError;

    fn try_from(s: String) -> Result<Self, SyncError> {
        BranchId::parse(&s)
    }
}

impl From<BranchId> for String {
    fn from(id: BranchId) -> String {
        id.0
    }
}

impl fmt::Display for BranchId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for BranchId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BranchId({})", self.0)
    }
}

/// A line of work: the project itself, or a branch of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Line {
    #[default]
    Main,
    Branch(BranchId),
}

impl Line {
    pub fn branch(&self) -> Option<&BranchId> {
        match self {
            Line::Main => None,
            Line::Branch(id) => Some(id),
        }
    }

    /// How the history stores it (`from`, merge records): `""` is the main line.
    pub(crate) fn key(&self) -> &str {
        self.branch().map_or("", BranchId::as_str)
    }

    pub(crate) fn from_key(key: &str) -> Option<Line> {
        if key.is_empty() {
            Some(Line::Main)
        } else {
            BranchId::parse(key).ok().map(Line::Branch)
        }
    }
}

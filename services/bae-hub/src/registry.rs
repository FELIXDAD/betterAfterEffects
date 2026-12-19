//! The hub's projects: `<data>/projects/<id>/`, loaded on first connection and
//! unloaded again after a while without connections.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::config::HubConfig;
use crate::error::HubError;
use crate::project::{PeerStatus, Project, ProjectId, ProjectStatus};

/// A project's slot: its lock serializes loading and unloading that project
/// without blocking the others.
type Slot = Arc<Mutex<Option<Arc<Project>>>>;

/// One entry of the project list.
#[derive(Clone, Debug, Serialize)]
pub struct ProjectSummary {
    pub id: String,
    /// In memory right now.
    pub loaded: bool,
    /// Documents (sublayers and history) the hub holds; only known while loaded.
    pub docs: Option<usize>,
    pub peers: Vec<PeerStatus>,
    /// Size of the project directory.
    pub disk_bytes: u64,
    /// `false` when the project directory could not be written recently.
    pub saving: bool,
    /// Documents whose edits are relayed but not saved (only while loaded;
    /// spec 4.3): the hub's own log of them is of a newer format version,
    /// written by a newer bae-hub on this data directory (run that one
    /// again); or it lacks edits and is being rewritten from a snapshot
    /// (usually for a moment); or the snapshot to rewrite it with is larger
    /// than a log record (1 GiB). The hub's log says which.
    pub not_saved: Vec<String>,
    /// Documents whose log is saved but not compacted (only while loaded,
    /// left out when empty): their snapshot is larger than a log record
    /// (1 GiB), so the log keeps growing with edits. One also in
    /// `not_saved` (its log fell behind and is being rewritten) is not
    /// saved until its log is rewritten; if the snapshot to rewrite it with
    /// does not fit either, it is only in `not_saved`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_compacted: Vec<String>,
    /// Protocol messages received from / sent to clients since loaded.
    pub messages_received: u64,
    pub messages_sent: u64,
}

impl ProjectSummary {
    /// Project `id` of `disk_bytes` on disk, and `status` if it is loaded.
    fn new(id: &ProjectId, disk_bytes: u64, status: Option<ProjectStatus>) -> Self {
        ProjectSummary {
            id: id.to_string(),
            loaded: status.is_some(),
            docs: status.as_ref().map(|s| s.docs),
            peers: status.as_ref().map(|s| s.peers.clone()).unwrap_or_default(),
            disk_bytes,
            saving: status.as_ref().is_none_or(|s| s.store_ok),
            not_saved: status
                .as_ref()
                .map(|s| s.not_saved.clone())
                .unwrap_or_default(),
            not_compacted: status
                .as_ref()
                .map(|s| s.not_compacted.clone())
                .unwrap_or_default(),
            messages_received: status.as_ref().map_or(0, |s| s.messages_received),
            messages_sent: status.as_ref().map_or(0, |s| s.messages_sent),
        }
    }
}

pub(crate) struct Registry {
    root: PathBuf,
    config: Arc<HubConfig>,
    slots: Mutex<HashMap<ProjectId, Slot>>,
}

impl Registry {
    pub fn new(config: Arc<HubConfig>) -> Result<Self, HubError> {
        let root = config.projects_dir();
        fs::create_dir_all(&root).map_err(HubError::io(&root))?;
        Ok(Registry {
            root,
            config,
            slots: Mutex::new(HashMap::new()),
        })
    }

    fn slot(&self, id: &ProjectId) -> Slot {
        self.slots
            .lock()
            .expect("slots lock")
            .entry(id.clone())
            .or_default()
            .clone()
    }

    fn all_slots(&self) -> Vec<(ProjectId, Slot)> {
        self.slots
            .lock()
            .expect("slots lock")
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// The running project `id`, loading it if needed (blocks while it loads).
    /// A missing project is created when `create` is set (write access),
    /// otherwise it is an error.
    pub fn open(&self, id: &ProjectId, create: bool) -> Result<Arc<Project>, HubError> {
        let slot = self.slot(id);
        let mut guard = slot.lock().expect("slot lock");
        if let Some(p) = guard.as_ref() {
            if p.is_running() {
                return Ok(p.clone());
            }
            tracing::warn!(project = %id, "project relay stopped unexpectedly; reloading");
        }
        if let Some(old) = guard.take() {
            old.shutdown();
        }
        let dir = self.root.join(id.as_str());
        if !dir.is_dir() {
            if !create {
                return Err(HubError::NoSuchProject(id.to_string()));
            }
            fs::create_dir_all(&dir).map_err(HubError::io(&dir))?;
            tracing::info!(project = %id, "project created");
        }
        let project = Project::open(id.clone(), dir, &self.config)?;
        *guard = Some(project.clone());
        Ok(project)
    }

    /// Unload projects nobody has been connected to for `idle`.
    pub fn unload_idle(&self, idle: Duration) {
        let now = Instant::now();
        for (id, slot) in self.all_slots() {
            // Someone is loading it right now: not idle.
            let Ok(mut guard) = slot.try_lock() else {
                continue;
            };
            let expired = guard.as_ref().is_some_and(|p| {
                p.status()
                    .idle_since
                    .is_some_and(|t| now.saturating_duration_since(t) >= idle)
            });
            if expired && let Some(p) = guard.take() {
                p.shutdown();
                tracing::info!(project = %id, "idle project unloaded");
            }
        }
    }

    /// Stop every project (hub shutdown), side by side: each waits up to a
    /// couple of seconds for its clients to answer that the hub is going
    /// away, and those waits do not add up.
    pub fn shutdown(&self) {
        let mut stopping = Vec::new();
        for (_, slot) in self.all_slots() {
            let mut guard = slot.lock().expect("slot lock");
            if let Some(p) = guard.take() {
                p.begin_shutdown();
                stopping.push(p);
            }
        }
        for p in stopping {
            p.wait_stopped();
        }
    }

    /// The running project `id`, if loaded (and not being loaded right now).
    fn loaded(&self, id: &ProjectId) -> Option<Arc<Project>> {
        let slot = self.slots.lock().expect("slots lock").get(id).cloned()?;
        let guard = slot.try_lock().ok()?;
        guard.as_ref().filter(|p| p.is_running()).cloned()
    }

    /// Every project on disk, sorted by ID.
    pub fn list(&self) -> Result<Vec<ProjectSummary>, HubError> {
        Ok(scan(&self.root)?
            .into_iter()
            .map(|(id, disk_bytes)| {
                ProjectSummary::new(&id, disk_bytes, self.loaded(&id).map(|p| p.status()))
            })
            .collect())
    }

    /// Number of loaded projects and connected clients.
    pub fn counts(&self) -> (usize, usize) {
        let mut projects = 0;
        let mut peers = 0;
        for (id, _) in self.all_slots() {
            if let Some(p) = self.loaded(&id) {
                projects += 1;
                peers += p.status().peers.len();
            }
        }
        (projects, peers)
    }
}

fn scan(root: &Path) -> Result<Vec<(ProjectId, u64)>, HubError> {
    let mut out = Vec::new();
    for entry in fs::read_dir(root).map_err(HubError::io(root))? {
        let Ok(entry) = entry else { continue };
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if let Ok(id) = ProjectId::new(&name) {
            out.push((id, dir_size(&entry.path(), 0)));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn dir_size(dir: &Path, depth: usize) -> u64 {
    if depth > 16 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path(), depth + 1),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `/v1/projects` lists `not_saved` as before and `not_compacted` only
    /// when it is not empty, so readers that know only the older fields
    /// see what they did.
    #[test]
    fn not_compacted_is_left_out_when_empty() {
        let mut summary = ProjectSummary {
            id: "film".into(),
            loaded: true,
            docs: Some(2),
            peers: Vec::new(),
            disk_bytes: 0,
            saving: true,
            not_saved: vec!["anim/a".into()],
            not_compacted: Vec::new(),
            messages_received: 0,
            messages_sent: 0,
        };
        let json = serde_json::to_value(&summary).unwrap();
        assert_eq!(json["not_saved"], serde_json::json!(["anim/a"]));
        assert!(json.get("not_compacted").is_none(), "{json}");
        summary.not_compacted = vec!["anim/b".into()];
        let json = serde_json::to_value(&summary).unwrap();
        assert_eq!(json["not_compacted"], serde_json::json!(["anim/b"]));
    }

    /// A loaded project's entry takes what is not saved and what is not
    /// compacted from its status (`Registry::list`, `/v1/projects`); an
    /// unloaded one lists neither.
    #[test]
    fn the_listing_takes_what_is_not_saved_from_the_status() {
        let id = ProjectId::new("film").unwrap();
        let status = ProjectStatus {
            docs: 3,
            store_ok: true,
            not_saved: vec!["anim/a".into()],
            not_compacted: vec!["anim/b".into()],
            ..ProjectStatus::default()
        };
        let json = serde_json::to_value(ProjectSummary::new(&id, 7, Some(status))).unwrap();
        assert_eq!(json["loaded"], true);
        assert_eq!(json["saving"], true);
        assert_eq!(json["docs"], 3);
        assert_eq!(json["not_saved"], serde_json::json!(["anim/a"]));
        assert_eq!(json["not_compacted"], serde_json::json!(["anim/b"]));
        let json = serde_json::to_value(ProjectSummary::new(&id, 7, None)).unwrap();
        assert_eq!(json["loaded"], false);
        assert_eq!(json["not_saved"], serde_json::json!([]));
        assert!(json.get("not_compacted").is_none(), "{json}");
    }
}

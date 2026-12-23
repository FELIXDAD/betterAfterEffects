//! What BAE learns about AE plug-ins while they render, kept across
//! sessions next to the describe cache: the plug-ins that walk other
//! layers' property trees (their frames come with the comp's trees from
//! the start, not after a frame that asked for them).

use std::collections::BTreeSet;
use std::path::PathBuf;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    walks_layers: BTreeSet<String>,
}

/// The learned facts, by effect match name.
pub struct Learned {
    path: PathBuf,
    stored: Mutex<Stored>,
}

impl Learned {
    /// What the file at `path` holds (nothing yet when there is none).
    pub fn load(path: PathBuf) -> Self {
        let stored = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Learned {
            path,
            stored: Mutex::new(stored),
        }
    }

    /// Whether effect `match_name` walks other layers' property trees.
    pub fn walks_layers(&self, match_name: &str) -> bool {
        self.stored.lock().walks_layers.contains(match_name)
    }

    /// Effect `match_name` walks other layers' property trees.
    pub fn learn_walks_layers(&self, match_name: &str) {
        let mut stored = self.stored.lock();
        if !stored.walks_layers.insert(match_name.to_owned()) {
            return;
        }
        let Ok(bytes) = serde_json::to_vec(&*stored) else {
            return;
        };
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&self.path, bytes) {
            tracing::warn!("{}: {e}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plug-in learned to walk layers is known in the next session.
    #[test]
    fn what_is_learned_is_known_next_time() {
        let path = std::env::temp_dir()
            .join(format!("bae-aex-learned-{}", std::process::id()))
            .join("aex-learned.json");
        let now = Learned::load(path.clone());
        assert!(!now.walks_layers("com.swarm.builder"));
        now.learn_walks_layers("com.swarm.builder");
        assert!(now.walks_layers("com.swarm.builder"));
        let next = Learned::load(path.clone());
        assert!(next.walks_layers("com.swarm.builder"));
        assert!(!next.walks_layers("PEDG2"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

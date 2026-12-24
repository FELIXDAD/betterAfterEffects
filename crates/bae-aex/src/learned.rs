//! What BAE learns about AE plug-ins while they render, kept across
//! sessions next to the describe cache: the plug-ins that ask about other
//! layers or walk their property trees (their frames come with that from
//! the start, not after a frame that asked for it).

use std::collections::BTreeSet;
use std::path::PathBuf;

use bae_aex_host::ipc::LayerDetail;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    asks_layers: BTreeSet<String>,
    #[serde(default)]
    walks_layers: BTreeSet<String>,
    #[serde(default)]
    asks_keys: BTreeSet<String>,
}

impl Stored {
    fn of(&mut self, what: LayerDetail) -> &mut BTreeSet<String> {
        match what {
            LayerDetail::Facts => &mut self.asks_layers,
            LayerDetail::Keys => &mut self.asks_keys,
            LayerDetail::Trees => &mut self.walks_layers,
        }
    }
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

    /// Whether effect `match_name` asks for this about layers.
    pub fn layers(&self, match_name: &str, what: LayerDetail) -> bool {
        self.stored.lock().of(what).contains(match_name)
    }

    /// Effect `match_name` asks for this about layers.
    pub fn learn_layers(&self, match_name: &str, what: LayerDetail) {
        let mut stored = self.stored.lock();
        if !stored.of(what).insert(match_name.to_owned()) {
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

    /// A plug-in learned to ask about layers is known in the next session.
    #[test]
    fn what_is_learned_is_known_next_time() {
        let path = std::env::temp_dir()
            .join(format!("bae-aex-learned-{}", std::process::id()))
            .join("aex-learned.json");
        let now = Learned::load(path.clone());
        let (facts, trees) = (LayerDetail::Facts, LayerDetail::Trees);
        assert!(!now.layers("com.swarm.builder", trees));
        now.learn_layers("com.swarm.builder", trees);
        now.learn_layers("PEDG2", facts);
        assert!(now.layers("com.swarm.builder", trees));
        let next = Learned::load(path.clone());
        assert!(next.layers("com.swarm.builder", trees));
        assert!(next.layers("PEDG2", facts) && !next.layers("PEDG2", trees));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

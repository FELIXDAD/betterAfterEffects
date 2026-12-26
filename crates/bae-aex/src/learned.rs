//! What BAE learns about AE plug-ins while they render, kept across
//! sessions next to the describe cache: the plug-ins that ask about other
//! layers or walk their property trees (their frames come with that from
//! the start, not after a frame that asked for it), and those whose frames
//! come sooner from several processes at once ([`crate::several`]).

use std::collections::{BTreeMap, BTreeSet};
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
    #[serde(default)]
    several: BTreeMap<String, Several>,
    #[serde(default)]
    marks_output: BTreeMap<String, Marks>,
}

/// Whether a plug-in's output had a watermark when it was asked last.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Marks {
    /// The plug-in file's stamp then.
    file: (u64, u64),
    marks: bool,
}

/// In how many processes at once a plug-in's frames are soonest there.
#[derive(Default, Serialize, Deserialize)]
struct Several {
    /// The plug-in file and graphics card it was found with.
    with: String,
    /// By the size of the frames ([`crate::several::size_of`]).
    sizes: BTreeMap<u32, Found>,
}

/// How many frames of a plug-in to render at once, each in a process of its own.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum AtOnce {
    /// More take as long and hold their memory for nothing.
    One,
    /// Two are faster; they have to wait for each other too much for a third.
    Two,
    /// As many as there is room for.
    Many,
}

/// What was found out about frames of a size.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Found {
    pub at_once: AtOnce,
    /// How long a frame took alone, in milliseconds.
    pub ms: f64,
    /// How many times the frames of one two at once were.
    #[serde(default)]
    pub times: f64,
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
            .and_then(|b| bae_model::read_json(&b).ok())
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
        if stored.of(what).insert(match_name.to_owned()) {
            self.save(&stored);
        }
    }

    /// Whether effect `match_name` of the plug-in file with this stamp put a watermark on its
    /// output when it was asked last.
    pub(crate) fn marks_output(&self, match_name: &str, file: (u64, u64)) -> Option<bool> {
        let stored = self.stored.lock();
        let marks = stored.marks_output.get(match_name)?;
        (marks.file == file).then_some(marks.marks)
    }

    /// Notes it.
    pub(crate) fn learn_marks_output(&self, match_name: &str, file: (u64, u64), marks: bool) {
        let mut stored = self.stored.lock();
        let now = Marks { file, marks };
        if stored.marks_output.insert(match_name.to_owned(), now) != Some(now) {
            self.save(&stored);
        }
    }

    /// What was found out about several processes for effect `match_name`'s frames
    /// of `size`, `with` this plug-in file and graphics card.
    pub(crate) fn several(&self, match_name: &str, with: &str, size: u32) -> Option<Found> {
        let stored = self.stored.lock();
        let several = stored.several.get(match_name)?;
        let found = several.sizes.get(&size).copied();
        found.filter(|_| several.with == with)
    }

    /// Notes it (`None`: it is to be found out again).
    pub(crate) fn learn_several(
        &self,
        match_name: &str,
        with: &str,
        size: u32,
        found: Option<Found>,
    ) {
        let mut stored = self.stored.lock();
        let several = stored.several.entry(match_name.to_owned()).or_default();
        if several.with != with {
            *several = Several {
                with: with.to_owned(),
                sizes: BTreeMap::new(),
            };
        }
        match found {
            Some(found) => several.sizes.insert(size, found),
            None => several.sizes.remove(&size),
        };
        self.save(&stored);
    }

    fn save(&self, stored: &Stored) {
        let Ok(bytes) = serde_json::to_vec(stored) else {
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

    /// Whether a plug-in has a licence is known in the next session, until its file is
    /// another one.
    #[test]
    fn a_watermark_is_known_of_the_file_that_had_it() {
        let dir = std::env::temp_dir().join(format!("bae-aex-marks-{}", std::process::id()));
        let path = dir.join("aex-learned.json");
        let learned = Learned::load(path.clone());
        assert_eq!(learned.marks_output("Glow", (1, 2)), None);
        learned.learn_marks_output("Glow", (1, 2), true);
        let next = Learned::load(path);
        assert_eq!(next.marks_output("Glow", (1, 2)), Some(true));
        assert_eq!(next.marks_output("Glow", (1, 3)), None);
        next.learn_marks_output("Glow", (1, 2), false);
        assert_eq!(next.marks_output("Glow", (1, 2)), Some(false));
        let _ = std::fs::remove_dir_all(dir);
    }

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
        // Several processes: until the plug-in or the card is another one.
        let found = Found {
            at_once: AtOnce::One,
            ms: 69.5,
            times: 1.08,
        };
        assert_eq!(next.several("S_Glow", "13.0, M6", 11), None);
        next.learn_several("S_Glow", "13.0, M6", 11, Some(found));
        let next = Learned::load(path.clone());
        assert!(next.layers("PEDG2", facts));
        assert_eq!(next.several("S_Glow", "13.0, M6", 11), Some(found));
        assert_eq!(next.several("S_Glow", "13.0, M6", 10), None);
        assert_eq!(next.several("S_Glow", "13.1, M6", 11), None);
        next.learn_several("S_Glow", "13.1, M6", 10, Some(found));
        assert_eq!(next.several("S_Glow", "13.0, M6", 11), None);
        next.learn_several("S_Glow", "13.1, M6", 10, None);
        assert_eq!(next.several("S_Glow", "13.1, M6", 10), None);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

//! What scripts with a window of their own wait for: a save, another project, a render.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use bae_actions::Invocation;
use serde_json::{Value, json};

use super::ScriptSave;

type Result<T> = std::result::Result<T, String>;

/// The action that does what the script `{"id": …}` asked for.
pub const APPLY: &str = "motion.file.jsx_application";

/// What Cancel does at a question that came of the project script `window`
/// asked for: the script goes on with the open one.
pub fn keep_project(window: u64) -> Invocation {
    Invocation::with_params(APPLY, json!({"id": window, "kept": true}))
}

/// How far a script's request is.
pub enum Phase {
    Issued,
    Save(Option<PathBuf>),
    Rendering(Vec<u64>),
    /// The project the script opens is being read.
    Reading,
    Ready(Result<Value>),
}

/// The requests of all scripts, by their windows.
#[derive(Default, Clone)]
pub struct Requests(Arc<Mutex<BTreeMap<u64, Phase>>>);

impl Requests {
    pub fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Phase>> {
        self.0.lock().unwrap()
    }

    /// The save the script of window `id` waits for.
    pub fn take_save(&self, id: u64) -> Option<ScriptSave> {
        let mut map = self.lock();
        if matches!(map.get(&id), Some(Phase::Save(_)))
            && let Some(Phase::Save(path)) = map.insert(id, Phase::Issued)
        {
            let requests = self.clone();
            return Some(ScriptSave::for_window(path, move |result| {
                requests.finish(id, result.map(|text| json!(text)));
            }));
        }
        None
    }
    pub fn finish(&self, id: u64, result: Result<Value>) {
        self.lock().insert(id, Phase::Ready(result));
    }
    /// The script `id` waits for the project it opens to be read.
    pub fn reading(&self, id: u64) {
        self.lock().insert(id, Phase::Reading);
    }
    /// The project was read, and is the open one or did not open. Whether a
    /// script waited for it.
    pub fn read(&self, result: Result<()>) -> bool {
        let mut waited = false;
        for phase in self.lock().values_mut() {
            if matches!(phase, Phase::Reading) {
                *phase = Phase::Ready(result.clone().map(|()| json!(true)));
                waited = true;
            }
        }
        waited
    }
}

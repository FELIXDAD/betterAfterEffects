//! Projects closed whose last edits are not in their files yet
//! (`<state>/put-away.json`): noted before BAE puts one away and forgotten
//! when it is done, so a process that was ended before, a full disk or a NAS
//! that was away leave the note, and the next launch does it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bae_sync::ClientId;
use serde::{Deserialize, Serialize};

use super::links::HowToLeave;

/// The file's name in the state folder.
pub const FILE_NAME: &str = "put-away.json";

/// The note, or none (tests, headless).
#[derive(Clone, Default)]
pub struct Pending(Option<Arc<Mutex<PathBuf>>>);

/// One project of the note.
pub(super) struct ToDo {
    pub place: PathBuf,
    pub how: HowToLeave,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    /// The client whose edits its user gave up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    give_up: Option<String>,
}

impl Pending {
    pub fn in_file(file: PathBuf) -> Self {
        Pending(Some(Arc::new(Mutex::new(file))))
    }

    pub(super) fn note(&self, place: &Path, how: &HowToLeave) {
        self.change(|list| {
            list.retain(|e| e.path != place);
            list.push(Entry {
                path: place.to_owned(),
                give_up: match how {
                    HowToLeave::Keep => None,
                    HowToLeave::GiveUp(client) => Some(client.as_str().to_owned()),
                },
            });
        });
    }

    pub(super) fn forget(&self, place: &Path) {
        self.change(|list| list.retain(|e| e.path != place));
    }

    pub(super) fn read(&self) -> Vec<ToDo> {
        let Some(file) = &self.0 else {
            return Vec::new();
        };
        let file = file.lock().unwrap();
        read(&file)
            .into_iter()
            .map(|e| ToDo {
                place: e.path,
                how: match e.give_up.and_then(|id| ClientId::new(&id).ok()) {
                    Some(client) => HowToLeave::GiveUp(client),
                    None => HowToLeave::Keep,
                },
            })
            .collect()
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Entry>)) {
        let Some(file) = &self.0 else {
            return;
        };
        let file = file.lock().unwrap();
        let mut list = read(&file);
        let before = list.len();
        change(&mut list);
        let written = if list.is_empty() {
            if before == 0 {
                return;
            }
            std::fs::remove_file(&*file)
        } else {
            let json = serde_json::to_vec(&list).expect("serializes");
            file.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&*file, json))
        };
        if let Err(error) = written {
            tracing::debug!("{}: {error}", file.display());
        }
    }
}

fn read(file: &Path) -> Vec<Entry> {
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

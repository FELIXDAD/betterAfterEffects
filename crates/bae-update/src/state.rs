//! How far an update is: `state.json` where the new version waits. It outlives crashes and
//! power cuts; whoever starts next reads how to go on.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Problem;
use crate::patience::patiently;
use crate::place::Place;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// The new version waits, checked.
    Ready,
    /// Its files are being put in place. The old ones are all kept.
    Swapping,
    /// It is in place and has not shown a window yet.
    Trying,
    /// It works.
    Good,
    /// The old one is being put back.
    Returning,
    /// The old one is back.
    Back,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub from: String,
    pub to: String,
    pub phase: Phase,
    /// The files of the package ([`crate::Kind::Folder`]), the program last.
    #[serde(default)]
    pub files: Vec<String>,
    /// Those of them that were not there before.
    #[serde(default)]
    pub added: Vec<String>,
    /// How often the new version was started since it is in place.
    #[serde(default)]
    pub starts: u32,
    /// How often it was tried to put the old one back.
    #[serde(default)]
    pub returns: u32,
    /// Why the old one is back.
    #[serde(default)]
    pub why: Option<Problem>,
}

/// `file`, held until it is dropped or this program ends; `None`: another one holds it.
pub(crate) fn locked(file: &Path) -> io::Result<Option<File>> {
    let mut open = File::options();
    // (Windows locks only what is open for reading or writing, not for appending alone.)
    let file = open.create(true).read(true).append(true).open(file)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

impl Place {
    pub(crate) fn state_file(&self) -> PathBuf {
        self.waiting.join("state.json")
    }

    /// Held by the step between two versions as long as it goes on ([`crate::step`]); let go of
    /// by the system however it ends. `None`: another one holds it.
    pub(crate) fn hold(&self) -> io::Result<Option<File>> {
        locked(&self.waiting.join("lock"))
    }

    /// How far it is; `None`: there is no update. What cannot be read right now, or makes no
    /// sense, is an error and says neither ([`Self::state`] waits a while for it).
    pub(crate) fn read_state(&self) -> io::Result<Option<State>> {
        match std::fs::read(self.state_file()) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn state(&self) -> io::Result<Option<State>> {
        patiently(|| self.read_state())
    }

    /// Whether the version that was put in place has said that it works. (Its program changes the
    /// state as soon as it starts: in that moment nobody else may be able to read it.)
    pub(crate) fn works(&self) -> bool {
        match self.read_state() {
            Ok(state) => state.is_none_or(|s| s.phase != Phase::Trying),
            Err(_) => false,
        }
    }

    pub(crate) fn set_state(&self, state: &State) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(state)?;
        patiently(|| bae_platform::settings::write_atomic(&self.state_file(), &bytes))
    }

    /// Nothing is left of any update. What a program still runs from stays until the next
    /// time, and so does the state, which says that it may go.
    pub(crate) fn clear(&self) {
        let mut all = true;
        for entry in std::fs::read_dir(&self.waiting)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path != self.state_file() {
                let gone = match path.is_dir() {
                    true => std::fs::remove_dir_all(&path),
                    false => std::fs::remove_file(&path),
                };
                all &= gone.is_ok();
            }
        }
        if all {
            let _ = std::fs::remove_file(self.state_file());
            let _ = std::fs::remove_dir(&self.waiting);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    #[test]
    fn only_a_state_that_was_read_says_that_a_version_works() {
        let folder = tempfile::tempdir().unwrap();
        let place = Place {
            kind: Kind::Folder,
            root: folder.path().to_owned(),
            waiting: folder.path().join(".update"),
        };
        std::fs::create_dir(&place.waiting).unwrap();
        // It cleaned up after itself.
        assert!(place.works() && place.state().unwrap().is_none());
        let mut state = State {
            from: "0.2.6".into(),
            to: "0.2.7".into(),
            phase: Phase::Trying,
            files: Vec::new(),
            added: Vec::new(),
            starts: 1,
            returns: 0,
            why: None,
        };
        place.set_state(&state).unwrap();
        assert!(!place.works());
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            let mut open = File::options();
            let alone = open.read(true).share_mode(0).open(place.state_file());
            let alone = alone.unwrap();
            assert!(place.read_state().is_err() && !place.works());
            drop(alone);
        }
        state.phase = Phase::Good;
        place.set_state(&state).unwrap();
        assert!(place.works());
        // Half of it.
        std::fs::write(place.state_file(), "{\"from\":").unwrap();
        assert!(place.read_state().is_err() && !place.works());
        // Something that cannot be read.
        std::fs::remove_file(place.state_file()).unwrap();
        std::fs::create_dir(place.state_file()).unwrap();
        assert!(place.read_state().is_err() && !place.works());
    }
}

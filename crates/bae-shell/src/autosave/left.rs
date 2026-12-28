//! Copies with changes that no project got (`<state>/unsaved-copies.json`): noted when a copy
//! is made and forgotten when its project is saved, or its changes are given up. A session that
//! ends otherwise (Force Quit, a crash of a plug-in, a power cut) runs no code and leaves the
//! note: the next one asks about the copy, as After Effects 27 does, and until the user has
//! opened it or does not want it, no newer copy takes its place.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::SystemTime;

use bae_model::ColdSort as _;
use serde::{Deserialize, Serialize};

/// The file's name in the state folder.
pub const FILE_NAME: &str = "unsaved-copies.json";

/// A copy with changes its project does not have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    /// `None`: a project without a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
    pub copy: PathBuf,
}

/// The note.
#[derive(Default)]
pub struct LeftCopies {
    file: Option<PathBuf>,
    /// Of the sessions before this one, the newest last.
    before: Vec<Left>,
    /// Theirs too, in folders that are not there now: not asked about.
    away: Vec<Left>,
    /// Of the open project (`Document::generation`).
    now: Option<(u64, Left)>,
    /// `before` once it was looked at: a copy may be on a share that takes its time.
    looking: Option<mpsc::Receiver<Vec<(Left, bool)>>>,
}

impl LeftCopies {
    /// What `file` notes. `crash`: what the crash of the last session left, newer than the
    /// copy auto-save made of the same project. `older`: a copy a version left that noted
    /// nothing. `wake` is called on another thread when
    /// [`LeftCopies::looked`] can tell what is there.
    pub fn read(
        file: PathBuf,
        crash: Option<PathBuf>,
        older: Option<PathBuf>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let mut before: Vec<Left> = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        before.extend(older.map(|copy| Left {
            project: None,
            copy,
        }));
        if let Some(copy) = crash {
            let same = |a: &Path, b: &Path| {
                use bae_host::copies::recovered;
                match (recovered(a), recovered(b)) {
                    // (Those of projects without a file have a number of their own.)
                    (Some(a), Some(b)) => a.dir == b.dir && a.name.starts_with(&b.name),
                    _ => false,
                }
            };
            let project = before.iter().rposition(|l| same(&l.copy, &copy));
            let project = project.and_then(|i| before.remove(i).project);
            before.push(Left { project, copy });
        }
        let (tx, rx) = mpsc::channel();
        let look = before.clone();
        let looking = (!before.is_empty()).then_some(rx);
        if looking.is_some() {
            let looked = move || {
                let _ = tx.send(look_at(look));
                if let Some(wake) = wake {
                    wake();
                }
            };
            let thread = std::thread::Builder::new().name("bae-left-copies".into());
            if let Err(error) = thread.spawn(looked) {
                tracing::warn!("copies of the last session are not looked for: {error}");
            }
        }
        LeftCopies {
            file: Some(file),
            before,
            away: Vec::new(),
            now: None,
            looking,
        }
    }

    /// Whether it is known by now which copies are there; true once.
    pub fn looked(&mut self) -> bool {
        let Some(found) = self.looking.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return false;
        };
        self.looking = None;
        // (What was opened or saved meanwhile is out already.)
        let known = std::mem::take(&mut self.before);
        for (left, there) in found {
            if known.contains(&left) {
                let list = if there {
                    &mut self.before
                } else {
                    &mut self.away
                };
                list.push(left);
            }
        }
        self.write();
        !self.before.is_empty()
    }

    /// The newest copy of the sessions before.
    pub fn newest(&self) -> Option<&Left> {
        self.before.last()
    }

    /// The copy they left of the project at `location`.
    pub fn of(&self, location: &Path) -> Option<&Left> {
        let mut all = self.before.iter().rev().chain(&self.away);
        all.find(|l| l.project.as_deref() == Some(location))
    }

    /// The copies that stay until the user has them.
    pub fn kept(&self) -> Vec<PathBuf> {
        self.before.iter().map(|l| l.copy.clone()).collect()
    }

    /// The open project (`generation`) has a new copy.
    pub fn note(&mut self, generation: u64, left: Left) {
        self.now = Some((generation, left));
        self.write();
    }

    /// Another project is open, or this one has everything (`settled`).
    pub fn settle(&mut self, generation: u64, settled: impl FnOnce() -> bool) {
        let Some((of, _)) = &self.now else {
            return;
        };
        if *of != generation || settled() {
            self.now = None;
            self.write();
        }
    }

    /// The copy is the open project now (`generation`): what is in it still has no file.
    /// Returns the project it is of, if that is known.
    pub fn opened(&mut self, copy: &Path, generation: u64) -> Option<PathBuf> {
        let of = self.before.iter().find(|l| l.copy == copy);
        let of = of.and_then(|l| l.project.clone());
        self.before.retain(|l| l.copy != copy);
        let copy = copy.to_owned();
        self.note(
            generation,
            Left {
                project: None,
                copy,
            },
        );
        of
    }

    /// The project at `location` got its changes back from its own folder.
    pub fn back(&mut self, location: &Path) {
        self.drop_if(|l| l.project.as_deref() == Some(location));
    }

    /// The user does not want to be asked about `copy` again.
    pub fn forget(&mut self, copy: &Path) {
        self.drop_if(|l| l.copy == copy);
    }

    fn drop_if(&mut self, drop: impl Fn(&Left) -> bool) {
        let count = self.before.len() + self.away.len();
        self.before.retain(|l| !drop(l));
        self.away.retain(|l| !drop(l));
        if self.before.len() + self.away.len() != count {
            self.write();
        }
    }

    fn write(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let now = self.now.iter().map(|(_, left)| left);
        let all: Vec<&Left> = self.away.iter().chain(&self.before).chain(now).collect();
        let written = if all.is_empty() {
            match std::fs::remove_file(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        } else {
            let json = serde_json::to_vec(&all).expect("serializes");
            file.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(file, json))
        };
        if let Err(error) = written {
            tracing::warn!("{}: {error}", file.display());
        }
    }
}

/// The copies by when they were made, and whether each is there. One that is not, in a folder
/// that is, was removed: out. (A folder that is not there may come back.)
fn look_at(mut copies: Vec<Left>) -> Vec<(Left, bool)> {
    copies.cold_sort_by_cached_key(|l| made(&l.copy));
    let there = |l: &Left| made(&l.copy).is_some();
    let removed = |l: &Left| !there(l) && l.copy.parent().is_some_and(Path::exists);
    copies.retain(|l| !removed(l));
    copies
        .into_iter()
        .map(|l| {
            let there = there(&l);
            (l, there)
        })
        .collect()
}

/// When the copy was made; `None`: it is not there.
pub fn made(copy: &Path) -> Option<SystemTime> {
    std::fs::metadata(copy).and_then(|m| m.modified()).ok()
}

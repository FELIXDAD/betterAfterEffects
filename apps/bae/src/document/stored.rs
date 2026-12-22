//! Named versions (`history.loro`) and branches (`branches/`) in the
//! project's `.bae` folder that could not be read when it was opened (#1060).
//! Until they can, the document writes neither and removes nothing there: an
//! empty history saved over the file would lose every version in it, and
//! saving the branches would remove every branch folder that history does
//! not list. The project itself is saved as usual. Each save of the project
//! reads them again first; once they can be read they are merged into what
//! is in memory, so the versions and branches made in the meantime are kept.

use std::path::{Path, PathBuf};

use bae_model::{Stage, Sublayer};
use bae_sync::{History, Line, Lines};

use crate::i18n::tr;

/// A file or folder of the project that could not be read, and why.
#[derive(Clone, Debug)]
pub struct Unreadable {
    pub path: PathBuf,
    pub error: String,
}

/// What of the project's `.bae` folder could not be read.
#[derive(Default)]
pub(super) struct Unread {
    /// `history.loro` (the named versions and the list of branches).
    pub history: Option<Unreadable>,
    /// The branches' documents under `branches/`.
    pub branches: Option<Unreadable>,
    /// For the user, not shown yet.
    pub notice: Option<StorageNotice>,
}

impl Unread {
    /// The named versions and branches are not written while this is set.
    pub fn first(&self) -> Option<&Unreadable> {
        self.history.as_ref().or(self.branches.as_ref())
    }

    /// `history.loro` in `dir` could not be read.
    pub fn history_unreadable(&mut self, dir: &Path, error: &bae_agent::HistoryError) {
        let error = match error {
            bae_agent::HistoryError::Unreadable { source, .. } => source.to_string(),
            other => other.to_string(),
        };
        self.history = Some(Unreadable {
            path: dir.join(bae_sync::history::HISTORY_FILE),
            error,
        });
    }

    /// The branches in `dir` could not be read.
    pub fn branches_unreadable(&mut self, dir: &Path, error: impl std::fmt::Display) {
        self.branches = Some(Unreadable {
            path: dir.join(bae_sync::BRANCHES_DIR),
            error: error.to_string(),
        });
    }

    /// Tell the user why versions and branches are not saved (an alert).
    pub fn tell(&mut self) {
        if let Some(text) = self.message() {
            self.notice = Some(StorageNotice::Unreadable(text));
        }
    }

    /// The alert's text: which file, what is not saved, what still is.
    pub fn message(&self) -> Option<String> {
        let (template, what) = match (&self.history, &self.branches) {
            (Some(h), _) => (HISTORY_UNREADABLE, h),
            (None, Some(b)) => (BRANCHES_UNREADABLE, b),
            (None, None) => return None,
        };
        Some(
            tr(template)
                .replace("{file}", &what.path.display().to_string())
                .replace("{error}", &what.error),
        )
    }

    /// A save wrote the project but not its versions (the status bar).
    pub fn not_saved(&self) -> Option<String> {
        self.first().map(|what| {
            tr(SAVED_WITHOUT_VERSIONS).replace("{file}", &what.path.display().to_string())
        })
    }
}

/// What the shell shows about the named versions and branches on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageNotice {
    /// They cannot be read: an alert.
    Unreadable(String),
    /// They could be read again and are saved with the project: the status bar.
    Recovered(String),
    /// The project was saved, they were not: the status bar.
    NotSaved(String),
}

pub(crate) const HISTORY_UNREADABLE: &str = "The named versions of this project cannot be read from “{file}”: {error}\n\nUntil that file can be read, BAE does not save named versions or branches, and leaves that file and the branches folder as they are. The project itself is saved as usual. Once the file can be read again (for example after the network drive reconnects or its permissions are fixed), save the project: the versions in the file and the ones made since are kept together.";
pub(crate) const BRANCHES_UNREADABLE: &str = "The branches of this project cannot be read from “{file}”: {error}\n\nUntil they can be read, BAE does not save branches or named versions, and leaves the branches folder and the named versions file as they are. The project itself is saved as usual. Once the files can be read again, save the project: the branches come back.";
pub(crate) const SAVED_WITHOUT_VERSIONS: &str =
    "Project saved. Named versions and branches were not saved: “{file}” cannot be read.";
pub(crate) const RECOVERED: &str =
    "The named versions and branches can be read again and were saved with the project.";

/// Merges the branches read again from the folder (`read`) into the ones in
/// memory: the line being edited (`stage`, which is `active`) and the idle
/// ones in `lines`. A Loro import, so edits made in the meantime are kept;
/// a branch only on disk is added.
pub(super) fn absorb(
    stage: &mut Stage,
    lines: &mut Lines,
    active: &Line,
    read: &Lines,
    history: &History,
) -> anyhow::Result<()> {
    let found: Vec<Line> = read
        .lines()
        .filter(|l| **l != Line::Main)
        .cloned()
        .collect();
    for line in found {
        let Some(reader) = read.snapshot_reader(&line, history) else {
            continue;
        };
        let on_disk = reader()?;
        if line == *active {
            import_layers(stage, &on_disk)?;
        } else if let Some(idle) = lines.stage_mut(&line) {
            import_layers(idle, &on_disk)?;
        } else if let Some(reader) = lines.snapshot_reader(&line, history) {
            // Plain documents (`Lines::refresh` made them while the files
            // could not be read): merged into a stage of their own.
            let mut idle = reader()?;
            import_layers(&mut idle, &on_disk)?;
            lines.insert(line, idle);
        } else {
            lines.insert(line, on_disk);
        }
    }
    Ok(())
}

/// Imports every sublayer of `from` into `into`, adding the ones it lacks
/// at their places.
fn import_layers(into: &mut Stage, from: &Stage) -> anyhow::Result<()> {
    for (i, id) in from.layer_stack().iter().enumerate() {
        let Some(layer) = from.sublayer(id) else {
            continue;
        };
        let bytes = layer.export_snapshot()?;
        if into.sublayer(id).is_some() {
            into.import_updates(id, &bytes)?;
        } else {
            let index = from.layer_stack()[..i]
                .iter()
                .filter(|s| into.sublayer(s).is_some())
                .count();
            into.insert_sublayer(Sublayer::from_snapshot(id.clone(), &bytes)?, index)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use bae_sync::{BranchId, Line};
    use bae_ui::Invocation;

    use super::StorageNotice;
    use crate::document::{Document, Outcome};

    fn create(doc: &mut Document, path: &str) {
        let inv = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": path, "prim_type": "Comp" }),
        );
        assert!(
            matches!(doc.run(&inv), Outcome::Changed),
            "prim.create {path}"
        );
    }

    fn has(doc: &Document, path: &str) -> bool {
        doc.stage().prim(&path.parse().unwrap()).is_some()
    }

    fn names(doc: &Document, line: &Line) -> Vec<String> {
        let mut names: Vec<String> = doc
            .versions()
            .lock()
            .history
            .named_checkpoints(line)
            .into_iter()
            .map(|c| c.name)
            .collect();
        names.sort();
        names
    }

    /// `history.loro` and everything under `branches/`, byte for byte.
    fn stored(project: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    out.insert(path.clone(), Vec::new());
                    walk(&path, out);
                } else {
                    out.insert(path.clone(), fs::read(&path).unwrap_or_default());
                }
            }
        }
        let mut out = BTreeMap::new();
        let history = project.join(bae_sync::history::HISTORY_FILE);
        let read = fs::read(&history)
            .unwrap_or_else(|e| format!("unreadable: {:?}", e.kind()).into_bytes());
        out.insert(history, read);
        walk(&project.join(bae_sync::BRANCHES_DIR), &mut out);
        out
    }

    /// A saved `.bae` project with a named version ("v1") and a branch with
    /// its own comp ("/OnBranch").
    fn project(dir: &Path) -> (PathBuf, BranchId) {
        let path = dir.join("Film.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as_folder(&path).unwrap();
        // Not the project's: it stays a folder.
        fs::write(path.join("notes.txt"), b"mine").unwrap();
        doc.create_version("v1", "").unwrap();
        let line = doc.create_branch("B", "", None).unwrap();
        create(&mut doc, "/OnBranch");
        doc.save().unwrap();
        doc.switch_line(&Line::Main).unwrap();
        doc.save().unwrap();
        let Line::Branch(id) = line else {
            unreachable!()
        };
        assert!(path.join("branches").join(id.as_str()).is_dir());
        (path, id)
    }

    /// Every way the document writes versions and branches, on a project
    /// whose versions or branches could not be read; `stored` must not change.
    fn write_every_way(doc: &mut Document, path: &Path, scratch: &Path) {
        let before = stored(path);
        let unchanged = |doc: &Document, what: &str| {
            assert!(
                stored(path) == before,
                "{what} changed history.loro or branches/ ({:?})",
                doc.unread.first()
            );
        };
        // Edit and save; Save As over another project folder; Save a Copy;
        // an auto-save copy.
        create(doc, "/Comp2");
        doc.save().unwrap();
        unchanged(doc, "save");
        assert_eq!(
            doc.take_storage_notice()
                .map(|n| matches!(n, StorageNotice::NotSaved(_))),
            Some(true)
        );
        doc.save_a_copy(&scratch.join("Copy.bae")).unwrap();
        unchanged(doc, "save a copy");
        doc.save_copy(&scratch.join("Auto.bae")).unwrap();
        unchanged(doc, "auto-save copy");
        // Version History: a new version (written with the next save),
        // rename, delete; a branch made, renamed and deleted.
        doc.create_version("v2", "").unwrap();
        doc.save_versions(true).unwrap();
        unchanged(doc, "save_versions");
        doc.create_version("gone", "").unwrap();
        let gone = doc.versions().lock().history.named_checkpoints(&Line::Main);
        let gone = gone.iter().find(|c| c.name == "gone").unwrap().id.clone();
        doc.rename_version(&gone, "renamed", "").unwrap();
        unchanged(doc, "rename_version");
        let renamed = doc.versions().lock().history.named_checkpoints(&Line::Main);
        let renamed = renamed
            .iter()
            .find(|c| c.name == "renamed")
            .unwrap()
            .id
            .clone();
        doc.delete_version(&renamed).unwrap();
        unchanged(doc, "delete_version");
        let line = doc.create_branch("C", "", None).unwrap();
        doc.switch_line(&Line::Main).unwrap();
        let Line::Branch(c) = line else {
            unreachable!()
        };
        doc.rename_branch(&c, "C2", "").unwrap();
        unchanged(doc, "rename_branch");
        doc.delete_branch(&c).unwrap();
        unchanged(doc, "delete_branch");
        // An automatic snapshot (a change, saved, then the interval).
        let start = Instant::now();
        doc.tick_versions(start);
        create(doc, "/Comp3");
        doc.save().unwrap();
        doc.tick_versions(start + Duration::from_secs(24 * 60 * 60));
        assert!(
            !doc.versions()
                .lock()
                .history
                .auto_snapshots(&Line::Main)
                .is_empty(),
            "an automatic snapshot was made"
        );
        unchanged(doc, "tick_versions");
        // An agent saving a named version through the app.
        let author = doc.author().clone();
        doc.with_agent_workspace(&bae_agent::Selection::default, |ws| {
            ws.history
                .create_checkpoint(&Line::Main, &ws.project.stage, &author, "by agent", "")
                .unwrap();
        });
        unchanged(doc, "an agent's version");
        // The project itself was saved.
        let mut reopened = Document::new(None);
        reopened.open(path).unwrap();
        assert!(has(&reopened, "/Comp2") && has(&reopened, "/Comp3"));
        // Save As over another project, in a document of its own (it moves
        // there): neither folder gets versions or branches.
        let mut other = Document::new(None);
        other.open(path).unwrap();
        other.save_as_replacing(&scratch.join("Copy.bae")).unwrap();
        unchanged(doc, "save as over another project");
        for copy in ["Copy.bae", "Auto.bae"] {
            assert!(!scratch.join(copy).join("history.loro").exists(), "{copy}");
            assert!(!scratch.join(copy).join("branches").exists(), "{copy}");
        }
    }

    fn opens_with_unreadable(doc: &mut Document, path: &Path, file: &str) {
        doc.open(path).unwrap();
        let Some(StorageNotice::Unreadable(text)) = doc.take_storage_notice() else {
            panic!("the user is told");
        };
        assert!(text.contains(file), "{text}");
    }

    /// After the file is back: the old versions and the branch, and the
    /// ones made meanwhile, all saved.
    fn comes_back(doc: &mut Document, path: &Path, branch: &BranchId) {
        doc.save().unwrap();
        let expected = ["by agent", "v1", "v2"];
        assert_eq!(names(doc, &Line::Main), expected);
        let mut reopened = Document::new(None);
        reopened.open(path).unwrap();
        assert_eq!(names(&reopened, &Line::Main), expected);
        assert!(has(&reopened, "/Comp3"));
        reopened.switch_line(&Line::Branch(branch.clone())).unwrap();
        assert!(has(&reopened, "/OnBranch"));
        assert_eq!(reopened.take_storage_notice(), None);
        assert!(matches!(
            doc.take_storage_notice(),
            Some(StorageNotice::Recovered(_))
        ));
    }

    fn unreadable_history(spoil: impl Fn(&Path), restore: impl Fn(&Path, &[u8])) {
        let tmp = tempfile::tempdir().unwrap();
        let (path, branch) = project(tmp.path());
        let file = path.join(bae_sync::history::HISTORY_FILE);
        let good = fs::read(&file).unwrap();
        spoil(&file);
        let mut doc = Document::new(None);
        opens_with_unreadable(&mut doc, &path, "history.loro");
        assert!(names(&doc, &Line::Main).is_empty());
        write_every_way(&mut doc, &path, tmp.path());
        restore(&file, &good);
        comes_back(&mut doc, &path, &branch);
    }

    #[test]
    fn a_damaged_history_is_not_written_over_and_comes_back() {
        unreadable_history(
            |file| fs::write(file, b"not a loro document").unwrap(),
            |file, good| fs::write(file, good).unwrap(),
        );
    }

    #[test]
    fn an_empty_history_file_is_not_written_over_and_comes_back() {
        unreadable_history(
            |file| fs::write(file, b"").unwrap(),
            |file, good| fs::write(file, good).unwrap(),
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_history_without_read_permission_is_not_written_over_and_comes_back() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |file: &Path, mode| {
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        };
        unreadable_history(
            |file| {
                mode(file, 0o000);
                if fs::read(file).is_ok() {
                    // Root reads anything: make it unreadable another way.
                    mode(file, 0o644);
                    fs::write(file, b"").unwrap();
                }
            },
            |file, good| {
                mode(file, 0o644);
                fs::write(file, good).unwrap();
            },
        );
    }

    #[test]
    fn damaged_branches_are_not_written_over_and_come_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (path, branch) = project(tmp.path());
        let folder = path.join("branches").join(branch.as_str());
        let docs: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        let good: Vec<Vec<u8>> = docs.iter().map(|p| fs::read(p).unwrap()).collect();
        for doc in &docs {
            fs::write(doc, b"not a loro document").unwrap();
        }
        let mut doc = Document::new(None);
        opens_with_unreadable(&mut doc, &path, "branches");
        assert_eq!(names(&doc, &Line::Main), ["v1"]);
        write_every_way(&mut doc, &path, tmp.path());
        for (file, bytes) in docs.iter().zip(&good) {
            fs::write(file, bytes).unwrap();
        }
        comes_back(&mut doc, &path, &branch);
    }

    /// No file is no versions yet, not an error: nothing to tell, and the
    /// first version is saved.
    #[test]
    fn a_project_without_a_history_file_saves_its_first_version() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("Film.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as_folder(&path).unwrap();
        // Projects from before named versions, or another app's.
        fs::remove_file(path.join("history.loro")).unwrap();
        let mut doc = Document::new(None);
        doc.open(&path).unwrap();
        assert_eq!(doc.take_storage_notice(), None);
        doc.create_version("v1", "").unwrap();
        doc.save().unwrap();
        assert_eq!(doc.take_storage_notice(), None);
        let history = bae_sync::History::load(&path).unwrap();
        assert_eq!(history.named_checkpoints(&Line::Main).len(), 1);
    }
}

//! The branch each project was last worked on, on this machine only
//! (`<state>/project-branches.json`): opening the project goes back to it.
//! Projects on their main line are not listed.

use std::path::{Path, PathBuf};

use bae_sync::{BranchId, Line};
use serde::{Deserialize, Serialize};

/// How many projects the list keeps (the newest).
const KEPT: usize = 50;
const FILE_NAME: &str = "project-branches.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    project: PathBuf,
    branch: BranchId,
}

fn read(file: &Path) -> Vec<Entry> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The branch `project` was last on here.
pub fn get(dirs: &bae_platform::AppDirs, project: &Path) -> Option<BranchId> {
    read(&dirs.state_file(FILE_NAME))
        .into_iter()
        .find(|e| e.project == project)
        .map(|e| e.branch)
}

/// `project` is on `line` now.
pub fn note(dirs: &bae_platform::AppDirs, project: &Path, line: &Line) {
    let file = dirs.state_file(FILE_NAME);
    let list = noted(read(&file), project, line);
    let written = std::fs::create_dir_all(dirs.state.as_path())
        .and_then(|()| std::fs::write(&file, serde_json::to_string(&list).unwrap()));
    if let Err(error) = written {
        tracing::debug!("project branches: {error}");
    }
}

fn noted(mut list: Vec<Entry>, project: &Path, line: &Line) -> Vec<Entry> {
    list.retain(|e| e.project != project);
    if let Some(branch) = line.branch() {
        list.insert(
            0,
            Entry {
                project: project.to_owned(),
                branch: branch.clone(),
            },
        );
    }
    list.truncate(KEPT);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_remembered_on_its_branch_and_forgotten_on_the_main_line() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = bae_platform::AppDirs::under_root(dir.path());
        let film = Path::new("/projects/Film.bae");
        let b = BranchId::parse("0193ab").unwrap();
        assert_eq!(get(&dirs, film), None);
        note(&dirs, film, &Line::Branch(b.clone()));
        note(&dirs, Path::new("/projects/Other.bae"), &Line::Main);
        assert_eq!(get(&dirs, film), Some(b));
        note(&dirs, film, &Line::Main);
        assert_eq!(get(&dirs, film), None);
    }
}

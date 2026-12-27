//! The folders of scripts: what in them is a script, and in which order menus list them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_model::ColdSort as _;

pub use bae_aex::Whose;

/// The scripts and panels in the menus, to look for them again while the app runs. The library
/// of a workspace that lists scripts puts it among the app's resources.
pub trait ScriptMenus: Send + Sync {
    /// Those in `folders` now; how many there are. Reads the disk, off the UI thread: the menus
    /// have what they had until all is read.
    fn search(&self, folders: Box<dyn FnOnce() -> Vec<(Whose, PathBuf)> + '_>) -> usize;
}

pub type SharedScriptMenus = Arc<dyn ScriptMenus>;

/// The folder in one of scripts that is for panels.
pub const PANELS_FOLDER: &str = "ScriptUI Panels";

/// Script files AE runs (`.jsx`, compiled `.jsxbin`) and plain JavaScript.
pub const EXTENSIONS: &[&str] = &["jsx", "jsxbin", "js"];

pub fn is_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Scripts in `dir`, sorted by file name.
pub fn installed_scripts(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_script(p))
        .collect();
    out.cold_sort();
    out
}

/// How many scripts and panels are in a folder of scripts.
pub fn count_scripts(dir: &Path) -> usize {
    let panels = installed_scripts(&dir.join(PANELS_FOLDER));
    scripts_below(dir).len() + panels.len()
}

/// What of a folder of scripts is not for the Scripts menu: panels are in the Window menu, and
/// what After Effects runs when it starts and ends is its own business.
const NOT_LISTED: &[&str] = &[PANELS_FOLDER, "Startup", "Shutdown"];

/// The scripts of a folder for the menu, as AE 26.2.1 lists them: those in it by name, then
/// those of the folders in it, but for a folder with its name in parentheses.
pub fn scripts_below(dir: &Path) -> Vec<PathBuf> {
    /// Folders in folders are looked into so deep.
    const DEEPEST: usize = 10;
    fn below(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        out.extend(installed_scripts(dir));
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut folders: Vec<PathBuf> = (entries.map(|e| e.path()))
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("(");
                let off = name.starts_with('(') && name.ends_with(')') || name.starts_with('.');
                let listed = depth > 0 || !NOT_LISTED.contains(&name);
                !off && listed && depth < DEEPEST && p.is_dir()
            })
            .collect();
        folders.cold_sort();
        folders.iter().for_each(|f| below(f, depth + 1, out));
    }
    let mut out = Vec::new();
    below(dir, 0, &mut out);
    out
}

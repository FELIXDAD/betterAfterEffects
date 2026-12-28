//! First launch: BAE takes over the Application Scripting preferences of the
//! newest After Effects on this computer (Preferences ▸ Scripting &
//! Expressions), so scripts and CEP panels that write files or reach the
//! network in After Effects also do in BAE.

use std::path::{Path, PathBuf};

/// BAE's key, After Effects' key in "Main Pref Section v2", and whether After
/// Effects stores the opposite.
const SCRIPTING: [(&str, &str, bool); 4] = [
    (
        "scripting_expressions.allow_scripts_to_write_files",
        "Pref_SCRIPTING_FILE_NETWORK_SECURITY",
        false,
    ),
    (
        "scripting_expressions.enable_javascript_debugger",
        "Pref_JAVASCRIPT_DEBUGGER",
        false,
    ),
    (
        "scripting_expressions.warn_user_when_executing_files",
        "Pref_WARN_WHEN_RUNNING_SCRIPTS",
        false,
    ),
    (
        "scripting_expressions.show_scripts_progress_dialog",
        "Pref_DISABLE_SCRIPTS_PROGRESS_DIALOG",
        true,
    ),
];

/// Where After Effects keeps one folder of preferences per version.
fn ae_prefs_root() -> Option<PathBuf> {
    if cfg!(windows) {
        bae_platform::dirs::user_config_dir().map(|d| d.join(r"Adobe\After Effects"))
    } else {
        bae_platform::dirs::home_dir().map(|h| h.join("Library/Preferences/Adobe/After Effects"))
    }
}

/// The preferences files of the highest version that has any. (AE makes a version's
/// folder also for other things.)
fn newest_prefs_files(root: &Path) -> Vec<PathBuf> {
    let versions = std::fs::read_dir(root).into_iter().flatten().flatten();
    let mut versions: Vec<(Vec<u32>, String, PathBuf)> = versions
        .filter_map(|entry| {
            let version = entry.file_name().to_str()?.to_owned();
            let number = version.split('.').map(str::parse);
            let number = number.collect::<Result<_, _>>().ok()?;
            Some((number, version, entry.path()))
        })
        .collect();
    versions.sort_unstable_by(|a, b| b.cmp(a));
    let files = |(_, version, folder): (_, String, PathBuf)| prefs_files(&folder, &version);
    versions
        .into_iter()
        .map(files)
        .find(|f| !f.is_empty())
        .unwrap_or_default()
}

/// The preferences files in `folder`, that of After Effects `version`: the main one,
/// `Adobe After Effects 26.2 Prefs.txt`, and the others it is split into
/// (`… Prefs-indep-general.txt`). AE writes the word "Prefs" in its own language
/// (`… 设置.txt` in Chinese). Of the sets of two languages the one written last counts.
fn prefs_files(folder: &Path, version: &str) -> Vec<PathBuf> {
    let begins = format!("Adobe After Effects {version} ");
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let all: Vec<(String, PathBuf)> = entries
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.strip_suffix(".txt")?.to_owned();
            name.starts_with(&begins).then(|| (name, entry.path()))
        })
        .collect();
    let is_part = |name: &str, of: &str| {
        let more = name.strip_prefix(of);
        more.is_some_and(|more| more.starts_with('-'))
    };
    let main = all
        .iter()
        .filter(|(name, _)| !all.iter().any(|(of, _)| is_part(name, of)))
        .max_by_key(|(_, path)| path.metadata().and_then(|m| m.modified()).ok());
    let Some((main, _)) = main else {
        return Vec::new();
    };
    let set = all
        .iter()
        .filter(|(name, _)| name == main || is_part(name, main));
    set.map(|(_, path)| path.clone()).collect()
}

/// The value of `key` in the "Main Pref Section v2" section of After Effects
/// preferences files (`"1"` or the byte form `01`). The section is in two of
/// them, each with keys of its own.
fn main_pref(text: &str, key: &str) -> Option<bool> {
    let quoted = format!("\"{key}\" = ");
    let mut in_main = false;
    for line in text.split(['\r', '\n']) {
        if line.starts_with('[') {
            in_main = line == "[\"Main Pref Section v2\"]";
        } else if in_main && let Some(value) = line.trim_start().strip_prefix(&quoted) {
            return value.trim_matches('"').parse::<i64>().ok().map(|v| v != 0);
        }
    }
    None
}

/// Sets BAE's scripting preferences from the text of After Effects' preferences files.
fn apply(prefs: &mut bae_prefs::Preferences, text: &str) -> bool {
    let mut changed = false;
    for (key, ae_key, opposite) in SCRIPTING {
        if let Some(on) = main_pref(text, ae_key) {
            changed |= prefs.set(key, on != opposite);
        }
    }
    changed
}

/// Called when BAE starts without a preferences file of its own.
pub fn import_scripting(store: &bae_prefs::PrefsStore) {
    let Some(root) = ae_prefs_root() else {
        return;
    };
    let mut text = String::new();
    for file in newest_prefs_files(&root) {
        match std::fs::read(&file) {
            Ok(bytes) => text += &(String::from_utf8_lossy(&bytes) + "\n"),
            Err(error) => tracing::warn!("cannot read {}: {error}", file.display()),
        }
    }
    let mut prefs = (*store.current()).clone();
    if apply(&mut prefs, &text) {
        tracing::info!("scripting preferences taken over from After Effects");
        if let Err(error) = store.set(prefs) {
            tracing::warn!("cannot save preferences: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AE_26_2: &str = "# Text File Version 1.1\r# After Effects Preferences\r\r[\"Extendscript\"]\r\t\"Pref_SCRIPTING_FILE_NETWORK_SECURITY\" = \"0\"\r\r[\"Main Pref Section v2\"]\r\t\"Disable ScriptUI\" = \"0\"\r\t\"Pref_DISABLE_SCRIPTS_PROGRESS_DIALOG\" = 01\r\t\"Pref_SCRIPTING_FILE_NETWORK_SECURITY\" = \"1\"\r\r[\"Misc Section\"]\r";
    const GENERAL: &str = "# Text File Version 1.1\r# After Effects Preferences\r\r[\"Main Pref Section v2\"]\r\t\"Pref_JAVASCRIPT_DEBUGGER\" = \"1\"\r";

    /// Writes a preferences file; `age`: how many hours ago.
    fn put(root: &Path, version: &str, rest: &str, text: &str, age: u64) {
        let folder = root.join(version);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("Adobe After Effects {version} {rest}"));
        std::fs::write(&file, text).unwrap();
        let file = std::fs::File::options().write(true).open(file).unwrap();
        let hours = std::time::Duration::from_secs(age * 3600);
        let then = std::time::SystemTime::now() - hours;
        file.set_modified(then).unwrap();
    }

    fn found(root: &Path) -> Vec<String> {
        let files = newest_prefs_files(root);
        let names = files.iter().map(|f| f.file_name().unwrap().to_str());
        let mut names: Vec<_> = names.map(|n| n.unwrap().to_owned()).collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn the_preferences_of_the_newest_after_effects_in_any_language() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        assert!(found(root).is_empty());
        // (Folders that are none of a version's, or have no preferences yet.)
        for folder in ["Scripts", "26.10"] {
            std::fs::create_dir(root.join(folder)).unwrap();
        }
        put(root, "25.6", "Prefs.txt", AE_26_2, 1);
        assert_eq!(found(root), ["Adobe After Effects 25.6 Prefs.txt"]);
        put(root, "26.2", "Prefs.txt", AE_26_2, 9);
        put(root, "26.2", "Prefs-indep-general.txt", GENERAL, 9);
        put(root, "26.2", "MC Prefs", "<xml/>", 0);
        let english = [
            "Adobe After Effects 26.2 Prefs-indep-general.txt",
            "Adobe After Effects 26.2 Prefs.txt",
        ];
        assert_eq!(found(root), english);
        // Since then it runs in Chinese.
        put(root, "26.2", "设置.txt", AE_26_2, 2);
        put(root, "26.2", "设置-indep-general.txt", GENERAL, 2);
        let chinese = [
            "Adobe After Effects 26.2 设置-indep-general.txt",
            "Adobe After Effects 26.2 设置.txt",
        ];
        assert_eq!(found(root), chinese);
    }

    #[test]
    fn the_scripting_preferences_are_taken_over() {
        let mut prefs = bae_prefs::Preferences::default();
        assert!(apply(&mut prefs, AE_26_2));
        assert!(prefs.bool("scripting_expressions.allow_scripts_to_write_files"));
        assert!(!prefs.bool("scripting_expressions.show_scripts_progress_dialog"));
        // Keys After Effects has not written keep BAE's defaults.
        assert!(prefs.bool("scripting_expressions.warn_user_when_executing_files"));
        assert!(!prefs.bool("scripting_expressions.enable_javascript_debugger"));
        assert!(!apply(&mut prefs, AE_26_2), "nothing left to change");
        // The debugger's is in another of the files, in a section of the same name.
        assert!(apply(&mut prefs, &format!("{AE_26_2}\n{GENERAL}")));
        assert!(prefs.bool("scripting_expressions.enable_javascript_debugger"));
    }
}

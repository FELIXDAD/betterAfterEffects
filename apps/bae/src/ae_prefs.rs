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

/// `<root>/<version>/Adobe After Effects <version> Prefs.txt` of the highest
/// version that has one.
fn newest_prefs_file(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version = entry.file_name().to_str()?.to_owned();
            let number: Vec<u32> = version
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            let file = entry
                .path()
                .join(format!("Adobe After Effects {version} Prefs.txt"));
            file.is_file().then_some((number, file))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, file)| file)
}

/// The value of `key` in the "Main Pref Section v2" section of an After
/// Effects preferences file (`"1"` or the byte form `01`).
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

/// Sets BAE's scripting preferences from After Effects' preferences file text.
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
    let Some(file) = ae_prefs_root().and_then(|root| newest_prefs_file(&root)) else {
        return;
    };
    let Ok(bytes) = std::fs::read(&file) else {
        return;
    };
    let mut prefs = (*store.current()).clone();
    if apply(&mut prefs, &String::from_utf8_lossy(&bytes)) {
        tracing::info!("scripting preferences taken over from {}", file.display());
        if let Err(error) = store.set(prefs) {
            tracing::warn!("cannot save preferences: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AE_26_2: &str = "# Text File Version 1.1\r# After Effects Preferences\r\r[\"Extendscript\"]\r\t\"Pref_SCRIPTING_FILE_NETWORK_SECURITY\" = \"0\"\r\r[\"Main Pref Section v2\"]\r\t\"Disable ScriptUI\" = \"0\"\r\t\"Pref_DISABLE_SCRIPTS_PROGRESS_DIALOG\" = 01\r\t\"Pref_SCRIPTING_FILE_NETWORK_SECURITY\" = \"1\"\r\r[\"Misc Section\"]\r";

    #[test]
    fn the_scripting_preferences_of_the_newest_after_effects() {
        let root = tempfile::tempdir().unwrap();
        for version in ["25.6", "26.2", "26.10"] {
            std::fs::create_dir(root.path().join(version)).unwrap();
        }
        std::fs::create_dir(root.path().join("Scripts")).unwrap();
        for version in ["25.6", "26.2"] {
            std::fs::write(
                root.path()
                    .join(format!("{version}/Adobe After Effects {version} Prefs.txt")),
                AE_26_2,
            )
            .unwrap();
        }
        assert_eq!(
            newest_prefs_file(root.path()).unwrap(),
            root.path().join("26.2/Adobe After Effects 26.2 Prefs.txt"),
            "26.10 has no preferences file"
        );

        let mut prefs = bae_prefs::Preferences::default();
        assert!(apply(&mut prefs, AE_26_2));
        assert!(prefs.bool("scripting_expressions.allow_scripts_to_write_files"));
        assert!(!prefs.bool("scripting_expressions.show_scripts_progress_dialog"));
        // Keys After Effects has not written keep BAE's defaults.
        assert!(prefs.bool("scripting_expressions.warn_user_when_executing_files"));
        assert!(!prefs.bool("scripting_expressions.enable_javascript_debugger"));
        assert!(!apply(&mut prefs, AE_26_2), "nothing left to change");
    }
}

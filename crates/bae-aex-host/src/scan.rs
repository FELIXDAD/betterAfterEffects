//! Finding installed AE effect plug-ins (spec §4.1): the folders AE loads
//! from, walked the way AE walks them, read without running anything.
//!
//! * macOS: `.plugin` and `.bundle` bundles; Windows: `.aex` files.
//! * Folders whose name is in parentheses are skipped (AE's convention for
//!   switching plug-ins off).
//! * The same match name twice: the higher effect version wins.
//! * Adobe's own effects (match names `ADBE …` inside an After Effects
//!   application folder) are left to BAE's native effects.
//! * Cineware and mocha shape are passed over ([`bae_model::effect::left_out`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::binary::read_plugin;
use crate::pipl::{CodeArch, PluginDescriptor, PluginKind};

/// The architecture BAE runs on.
pub const ARCH: CodeArch = if cfg!(windows) {
    CodeArch::WindowsX64
} else if cfg!(target_arch = "aarch64") {
    CodeArch::MacArm64
} else {
    CodeArch::MacX64
};

/// One installed effect.
#[derive(Clone, Debug)]
pub struct Installed {
    /// The plug-in file (`.plugin` / `.bundle` / `.aex`).
    pub path: PathBuf,
    /// Which of the file's effects (PiPL order).
    pub effect: u32,
    /// What its PiPL says.
    pub descriptor: PluginDescriptor,
    /// It is in an After Effects application folder (it comes with AE).
    pub in_ae: bool,
}

/// Where AE keeps plug-ins on this machine: the shared MediaCore folder and
/// the newest After Effects' own Plug-ins folder.
pub fn ae_folders() -> Vec<PathBuf> {
    let (common, inner) = if cfg!(windows) {
        (
            program_files().join(r"Adobe\Common\Plug-ins\7.0\MediaCore"),
            r"Support Files\Plug-ins",
        )
    } else {
        (
            PathBuf::from("/Library/Application Support/Adobe/Common/Plug-ins/7.0/MediaCore"),
            "Plug-ins",
        )
    };
    let mut folders = vec![common];
    folders.extend(newest_ae().map(|app| app.join(inner)));
    folders
}

fn program_files() -> PathBuf {
    std::env::var_os("ProgramFiles").map_or(PathBuf::from(r"C:\Program Files"), PathBuf::from)
}

/// The newest After Effects' application folder.
pub fn newest_ae() -> Option<PathBuf> {
    ae_apps(&apps()).pop()
}

/// Where applications are installed.
fn apps() -> PathBuf {
    if cfg!(windows) {
        program_files().join("Adobe")
    } else {
        PathBuf::from("/Applications")
    }
}

/// The After Effects application folders in `apps`, oldest first.
fn ae_apps(apps: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(apps)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("Adobe After Effects 20"))
        })
        .collect();
    found.sort();
    found
}

/// The animation presets that come with the newest After Effects that has
/// any (an uninstalled one can leave its folder behind): its name ("After
/// Effects 2026") and its Presets folder.
pub fn ae_presets() -> Option<(String, PathBuf)> {
    ae_presets_in(&apps())
}

fn ae_presets_in(apps: &Path) -> Option<(String, PathBuf)> {
    let inner = if cfg!(windows) {
        r"Support Files\Presets"
    } else {
        "Presets"
    };
    ae_apps(apps).into_iter().rev().find_map(|app| {
        let name = app.file_name()?.to_str()?;
        let name = name.strip_prefix("Adobe ").unwrap_or(name).to_owned();
        let folder = app.join(inner);
        folder.is_dir().then_some((name, folder))
    })
}

fn is_plugin(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("aex") => cfg!(windows),
        Some("plugin" | "bundle") => cfg!(target_os = "macos") && path.is_dir(),
        _ => false,
    }
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('(') && name.ends_with(')') {
            continue;
        }
        if is_plugin(&path) {
            out.push(path);
        } else if path.is_dir() && depth < 8 {
            walk(&path, depth + 1, out);
        }
    }
}

/// Whether the plug-in file is one of Cineware's (`Cineware_AE_Effect.aex`,
/// next to its exporter and others), by its name.
fn is_cineware(path: &Path) -> bool {
    path.file_stem()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().starts_with("cineware_ae_"))
}

/// Every effect in `folders` that BAE can offer, and why others are not
/// (for the log).
pub fn scan(folders: &[PathBuf]) -> (Vec<Installed>, Vec<String>) {
    let mut files = Vec::new();
    for folder in folders {
        walk(folder, 0, &mut files);
    }
    let adobe = |path: &Path| {
        path.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .starts_with("Adobe After Effects 20")
        })
    };
    let mut skipped = Vec::new();
    let mut by_name: BTreeMap<String, Installed> = BTreeMap::new();
    for path in files {
        if is_cineware(&path) {
            tracing::debug!("{}: BAE does not support Cineware", path.display());
            continue;
        }
        let file = match read_plugin(&path) {
            Ok(f) if f.effects.is_empty() && !adobe(&path) => {
                skipped.push(format!("{}: no PiPL", path.display()));
                continue;
            }
            Ok(f) => f,
            Err(e) => {
                skipped.push(e);
                continue;
            }
        };
        for (i, d) in file.effects.into_iter().enumerate() {
            let name = d.match_name.as_str().to_owned();
            if d.kind != PluginKind::Effect
                || (name.starts_with("ADBE ") && adobe(&path))
                || bae_model::effect::left_out(&name).is_some()
            {
                continue;
            }
            if !d.entry_points.iter().any(|e| e.arch == ARCH) {
                skipped.push(format!("{}: {name}: no {ARCH:?} code", path.display()));
                continue;
            }
            let found = Installed {
                path: path.clone(),
                effect: i as u32,
                descriptor: d,
                in_ae: adobe(&path),
            };
            match by_name.get(&name) {
                Some(have) if have.descriptor.version >= found.descriptor.version => {}
                _ => {
                    by_name.insert(name, found);
                }
            }
        }
    }
    (by_name.into_values().collect(), skipped)
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    /// The newest After Effects with a Presets folder; one that was removed
    /// but left its folder is passed over.
    #[test]
    fn presets_come_from_the_newest_after_effects_that_has_them() {
        let root = std::env::temp_dir().join(format!("bae-ae-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(ae_presets_in(&root), None);
        let inner = if cfg!(windows) {
            r"Support Files\Presets"
        } else {
            "Presets"
        };
        for (app, presets) in [("2025", true), ("2026", true), ("2027", false)] {
            let app = root.join(format!("Adobe After Effects {app}"));
            std::fs::create_dir_all(if presets { app.join(inner) } else { app }).unwrap();
        }
        assert_eq!(
            ae_presets_in(&root),
            Some((
                "After Effects 2026".to_owned(),
                root.join("Adobe After Effects 2026").join(inner)
            ))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod cineware_tests {
    use super::*;

    #[test]
    fn cinewares_files_are_known_by_their_name() {
        for (file, is) in [
            ("Cineware_AE_Effect.aex", true),
            ("CINEWARE_AE_LiveLink.plugin", true),
            ("Cineware Look.aex", false),
            ("Look_Cineware_AE_.aex", false),
        ] {
            assert_eq!(is_cineware(Path::new(file)), is, "{file}");
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::testing::{bundle, pipl_props};

    #[test]
    fn scanning_finds_bundles_in_subfolders_and_skips_what_ae_skips() {
        let root = std::env::temp_dir().join(format!("bae-aex-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let effect = |match_name: &str, version: u32| {
            pipl_props(&[
                (b"kind", b"eFKT".to_vec()),
                (b"ma64", b"\x0aEffectMain".to_vec()),
                (b"mi64", b"\x0aEffectMain".to_vec()),
                (b"eVER", (version << 19).to_be_bytes().to_vec()),
                (
                    b"eMNA",
                    [&[match_name.len() as u8][..], match_name.as_bytes()].concat(),
                ),
            ])
        };
        bundle(&root.join("Vendor/Glow.plugin"), &effect("Vendor Glow", 1));
        bundle(
            &root.join("Vendor/Glow 2.plugin"),
            &effect("Vendor Glow", 2),
        );
        bundle(&root.join("(Off)/Off.plugin"), &effect("Vendor Off", 1));
        bundle(
            &root.join("Deep/a/b/Blur.bundle"),
            &effect("Vendor Blur", 1),
        );
        // Cineware, by the file's name or the effect's; not another plug-in
        // that has the word in its name.
        bundle(
            &root.join("Cineware by Maxon/Cineware_AE_Effect.plugin"),
            &effect("Another Name", 1),
        );
        bundle(
            &root.join("Vendor/Movie.plugin"),
            &effect("CINEMA 4D Effect", 1),
        );
        bundle(
            &root.join("mochashape4ae_adobe.plugin"),
            &effect("ISL MochaShapeImporter", 1),
        );
        bundle(
            &root.join("Vendor/Cineware Look.plugin"),
            &effect("Vendor Look", 1),
        );
        let (found, skipped) = scan(std::slice::from_ref(&root));
        let names: Vec<_> = found
            .iter()
            .map(|f| {
                (
                    f.descriptor.match_name.as_str(),
                    f.path.file_name().unwrap().to_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                ("Vendor Blur", "Blur.bundle"),
                ("Vendor Glow", "Glow 2.plugin"),
                ("Vendor Look", "Cineware Look.plugin")
            ]
        );
        assert!(skipped.is_empty(), "{skipped:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

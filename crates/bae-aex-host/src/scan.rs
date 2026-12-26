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

use crate::binary::{read_plugin, registers_itself};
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

/// An After Effects on this machine.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct AfterEffects {
    /// The year in its name: 2026.
    year: u32,
    /// Its application folder.
    app: PathBuf,
}

/// Where AE keeps plug-ins on this machine: the shared MediaCore folder, on macOS
/// the user's own too, and the newest After Effects' own Plug-ins folder.
pub fn ae_folders() -> Vec<PathBuf> {
    let mut folders = if cfg!(windows) {
        vec![registry::common_plug_ins().unwrap_or_else(|| program_files().join(COMMON))]
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        std::iter::once(PathBuf::from("/"))
            .chain(home)
            .map(|root| root.join(COMMON))
            .collect()
    };
    folders.extend(newest_ae().map(|app| app.join(INNER).join("Plug-ins")));
    folders
}

const COMMON: &str = if cfg!(windows) {
    r"Adobe\Common\Plug-ins\7.0\MediaCore"
} else {
    "Library/Application Support/Adobe/Common/Plug-ins/7.0/MediaCore"
};

/// What of an application folder holds the program, its plug-ins and its presets.
const INNER: &str = if cfg!(windows) { "Support Files" } else { "" };

fn program_files() -> PathBuf {
    std::env::var_os("ProgramFiles").map_or(PathBuf::from(r"C:\Program Files"), PathBuf::from)
}

/// The newest After Effects' application folder.
pub fn newest_ae() -> Option<PathBuf> {
    installed_ae().pop().map(|ae| ae.app)
}

/// The After Effects of this machine, oldest first: in the folder applications are
/// installed in, and, on Windows, wherever its installer says it put one.
fn installed_ae() -> Vec<AfterEffects> {
    let apps = if cfg!(windows) {
        program_files().join("Adobe")
    } else {
        PathBuf::from("/Applications")
    };
    let mut found = ae_in(&apps);
    found.extend(registry::installed_ae());
    found.sort();
    found.dedup();
    found
}

/// The After Effects in the folder `apps`, oldest first.
fn ae_in(apps: &Path) -> Vec<AfterEffects> {
    let mut found: Vec<_> = std::fs::read_dir(apps)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let app = e.path();
            let year = app.file_name()?.to_str()?.strip_prefix(NAMED)?;
            let year = year.get(..4)?.parse().ok()?;
            Some(AfterEffects { year, app })
        })
        .collect();
    found.sort();
    found
}

/// How an After Effects' application folder is named, before the year.
const NAMED: &str = "Adobe After Effects ";

/// What After Effects' installer wrote down on Windows.
mod registry {
    use std::path::PathBuf;

    use bae_platform::registry;

    use super::{AfterEffects, year_of};

    const KEY: &str = r"SOFTWARE\Adobe\After Effects";

    /// The folder a value of an After Effects' key holds, if it is there.
    fn folder(version: &str, value: &str) -> Option<PathBuf> {
        let folder = PathBuf::from(registry::text(&format!(r"{KEY}\{version}"), value)?);
        folder.is_dir().then_some(folder)
    }

    /// The versions that have a key (26 of "26.0"), oldest first.
    fn versions() -> Vec<(u32, String)> {
        let keys = registry::keys(KEY).into_iter();
        let mut found: Vec<_> = keys
            .filter_map(|key| Some((key.split('.').next()?.parse().ok()?, key)))
            .collect();
        found.sort();
        found
    }

    pub fn installed_ae() -> Vec<AfterEffects> {
        let there = versions().into_iter().filter_map(|(major, version)| {
            // Of the program: `…\Support Files\`.
            let program = folder(&version, "InstallPath")?;
            Some(AfterEffects {
                year: year_of(major),
                app: program.parent()?.to_owned(),
            })
        });
        there.collect()
    }

    /// The folder of plug-ins for all of Adobe's programs.
    pub fn common_plug_ins() -> Option<PathBuf> {
        let mut versions = versions().into_iter().rev();
        versions.find_map(|(_, version)| folder(&version, "CommonPluginInstallPath"))
    }
}

/// The year in the name of version `major`: 26 is After Effects 2026, 18 was 2021.
fn year_of(major: u32) -> u32 {
    if major >= 22 {
        2000 + major
    } else {
        2003 + major
    }
}

/// The animation presets that come with the newest After Effects that has
/// any (an uninstalled one can leave its folder behind): its name ("After
/// Effects 2026") and its Presets folder.
pub fn ae_presets() -> Option<(String, PathBuf)> {
    presets_of(installed_ae())
}

fn presets_of(installed: Vec<AfterEffects>) -> Option<(String, PathBuf)> {
    installed.into_iter().rev().find_map(|ae| {
        let folder = ae.app.join(INNER).join("Presets");
        folder
            .is_dir()
            .then(|| (format!("After Effects {}", ae.year), folder))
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

/// What [`scan`] finds in AE's plug-in folders.
#[derive(Debug, Default)]
pub struct Found {
    /// Every effect that BAE can offer, by its PiPL.
    pub effects: Vec<Installed>,
    /// Why others are not offered, for the log.
    pub skipped: Vec<String>,
    /// Files without a PiPL that can be read, which say themselves what they are
    /// when they are asked ([`crate::binary::registers_itself`]); and whether each
    /// is in an After Effects application folder.
    pub unread: Vec<(PathBuf, bool)>,
    /// Files with a general plug-in (AEGP): what may offer effects a suite
    /// ([`crate::general`]).
    pub general: Vec<PathBuf>,
}

impl From<Vec<Installed>> for Found {
    fn from(effects: Vec<Installed>) -> Self {
        Found {
            effects,
            ..Found::default()
        }
    }
}

/// The effects in `folders`, without running any.
pub fn scan(folders: &[PathBuf]) -> Found {
    let mut files = Vec::new();
    for folder in folders {
        walk(folder, 0, &mut files);
    }
    let newest = newest_ae();
    let adobe = |path: &Path| {
        newest.as_ref().is_some_and(|app| path.starts_with(app))
            || path.components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .starts_with("Adobe After Effects 20")
            })
    };
    let (mut skipped, mut unread, mut general) = (Vec::new(), Vec::new(), Vec::new());
    let mut by_name: BTreeMap<String, Installed> = BTreeMap::new();
    for path in files {
        if is_cineware(&path) {
            tracing::debug!("{}: BAE does not support Cineware", path.display());
            continue;
        }
        let file = match read_plugin(&path) {
            Ok(f) if f.effects.is_empty() && !adobe(&path) => {
                match registers_itself(&path) {
                    Some(_) => unread.push((path, false)),
                    None => skipped.push(format!("{}: no PiPL", path.display())),
                }
                continue;
            }
            Ok(f) => f,
            Err(_) if registers_itself(&path).is_some() => {
                let in_ae = adobe(&path);
                unread.push((path, in_ae));
                continue;
            }
            Err(e) => {
                skipped.push(e);
                continue;
            }
        };
        for (i, d) in file.effects.into_iter().enumerate() {
            let name = d.match_name.as_str().to_owned();
            if d.kind == PluginKind::Aegp
                && d.entry_points.iter().any(|e| e.arch == ARCH)
                && general.last() != Some(&path)
            {
                general.push(path.clone());
            }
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
    Found {
        effects: by_name.into_values().collect(),
        skipped,
        unread,
        general,
    }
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
        assert_eq!(presets_of(ae_in(&root)), None);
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
            presets_of(ae_in(&root)),
            Some((
                "After Effects 2026".to_owned(),
                root.join("Adobe After Effects 2026").join(inner)
            ))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Installed elsewhere its folder can have any name; the version says the year.
    #[test]
    fn the_newest_after_effects_is_that_of_the_newest_year() {
        let ae = |year, app: &str| AfterEffects {
            year,
            app: app.into(),
        };
        let mut all = [
            ae(year_of(26), "/d/ae"),
            ae(2025, "/z/Adobe After Effects 2025"),
        ];
        all.sort();
        assert_eq!(all[1].app, Path::new("/d/ae"));
        assert_eq!([17, 18, 22, 25].map(year_of), [2020, 2021, 2022, 2025]);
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
        let Found {
            effects: found,
            skipped,
            ..
        } = scan(std::slice::from_ref(&root));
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

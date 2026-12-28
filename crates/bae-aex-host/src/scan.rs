//! Finding installed AE effect plug-ins (spec §4.1): the folders AE loads
//! from, walked the way AE walks them, read without running anything.
//!
//! * macOS: `.plugin` and `.bundle` bundles; Windows: `.aex` files.
//! * Folders whose name is in parentheses or begins with `~` are skipped (AE's
//!   convention for switching plug-ins off; [`switched_off`]).
//! * The same match name twice: the higher effect version wins, of the same
//!   version the one found first.
//! * Adobe's own effects (match names `ADBE …` inside an After Effects
//!   application folder) are left to BAE's native effects.
//! * Cineware and mocha shape are passed over ([`bae_model::effect::left_out`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::binary::{made_by_adobe, read_plugin, registers_itself};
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

/// Where AE keeps plug-ins on this machine: the Plug-ins folder of every After Effects,
/// the newest first (some plug-ins are installed for one version only, and an uninstalled
/// one leaves them behind), then those for all of Adobe's programs.
pub fn ae_folders() -> Vec<PathBuf> {
    let mut found = installed_ae();
    if !found.iter().any(AfterEffects::is_there) {
        // (One that was unpacked, not installed: nobody wrote down where.)
        let disks = bae_platform::disk::fixed().into_iter();
        let usual = disks.flat_map(|disk| USUAL.map(|folder| disk.join(folder)));
        found.extend(usual.flat_map(|folder| ae_in(&folder)));
        found.sort();
        found.dedup();
    }
    let own = found.into_iter().rev().map(|ae| ae.plug_ins());
    own.filter(|f| f.is_dir()).chain(common_folders()).collect()
}

/// Where people put programs on a disk of Windows.
const USUAL: [&str; 4] = ["", "Adobe", "Program Files", r"Program Files\Adobe"];

/// Where the program, its plug-ins, scripts and presets are in `folder`, if that is an After
/// Effects' (one that was copied here, which no installer wrote down): its name does not matter.
pub fn ae_in_folder(folder: &Path) -> Option<PathBuf> {
    let at = |inner: &str| AfterEffects {
        year: 0,
        app: folder.join(inner),
    };
    // (On Windows the user may have chosen `Support Files` itself.)
    let itself = cfg!(windows) && folder.join("AfterFX.exe").is_file();
    match itself {
        true => Some(folder.to_owned()),
        false => at("").is_there().then(|| folder.join(INNER)),
    }
}

/// How many plug-in files are in `folder`, as [`scan`] looks for them.
pub fn count(folder: &Path) -> usize {
    let mut found = Walked::default();
    walk(folder, 0, &mut found);
    found.files.len()
}

/// Where After Effects finds scripts, the newest first: with the program, then the user's own
/// (tried with AE 26.2.1 on macOS: next to its preferences, by version).
pub fn ae_script_folders() -> Vec<PathBuf> {
    let with_program = installed_ae().into_iter().rev();
    let with_program = with_program.map(|ae| ae.program().join("Scripts"));
    let settings = if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(r"Adobe\After Effects"))
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        home.map(|h| h.join("Library/Preferences/Adobe/After Effects"))
    };
    let own = settings.map(|d| scripts_by_version(&d)).unwrap_or_default();
    with_program.chain(own).filter(|f| f.is_dir()).collect()
}

/// `<settings>/26.2/Scripts` and those of other versions, the newest first.
fn scripts_by_version(settings: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(settings).into_iter().flatten().flatten();
    let mut found: Vec<(Vec<u32>, PathBuf)> = entries
        .filter_map(|e| {
            let name = e.file_name();
            let version = name.to_str()?.split('.').map(|n| n.parse().ok());
            Some((version.collect::<Option<_>>()?, e.path().join("Scripts")))
        })
        .collect();
    found.sort();
    found.into_iter().rev().map(|(_, path)| path).collect()
}

/// The folder of plug-ins for all of Adobe's programs (MediaCore); on macOS then the
/// user's own.
pub fn common_folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        // (Installers of plug-ins put them where most have it, wherever this one is.)
        let usual = program_files().join(COMMON);
        let named = registry::common_plug_ins().filter(|f| !same(f, &usual));
        named.into_iter().chain([usual]).collect()
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        std::iter::once(PathBuf::from("/"))
            .chain(home)
            .map(|root| root.join(COMMON))
            .collect()
    }
}

impl AfterEffects {
    /// The one in the folder `app`, whose name may say of which year it is.
    fn at(app: PathBuf) -> Self {
        let name = app.file_name().map(|n| n.to_string_lossy().into_owned());
        let year = name.and_then(|name| year_in(&name));
        let year = year.unwrap_or(0);
        Self { year, app }
    }

    /// What of its folder holds the program, its plug-ins and its presets.
    fn program(&self) -> PathBuf {
        let inner = self.app.join(INNER);
        // (A copy may have them right in its folder.)
        let copied = cfg!(windows) && !inner.is_dir() && self.app.join(PROGRAM).is_file();
        if copied { self.app.clone() } else { inner }
    }

    /// Its own plug-ins, and those installed for it alone.
    fn plug_ins(&self) -> PathBuf {
        self.program().join("Plug-ins")
    }

    /// Whether the program is there: an uninstalled one can leave its folder behind.
    fn is_there(&self) -> bool {
        if cfg!(windows) {
            return self.program().join(PROGRAM).is_file();
        }
        let entries = std::fs::read_dir(&self.app).into_iter().flatten().flatten();
        entries
            .map(|e| e.path())
            .any(|p| p.extension().is_some_and(|e| e == "app"))
    }
}

const COMMON: &str = if cfg!(windows) {
    r"Adobe\Common\Plug-ins\7.0\MediaCore"
} else {
    "Library/Application Support/Adobe/Common/Plug-ins/7.0/MediaCore"
};

/// What of an application folder holds the program, its plug-ins and its presets.
const INNER: &str = if cfg!(windows) { "Support Files" } else { "" };

/// After Effects itself, on Windows.
const PROGRAM: &str = "AfterFX.exe";

fn program_files() -> PathBuf {
    std::env::var_os("ProgramFiles").map_or(PathBuf::from(r"C:\Program Files"), PathBuf::from)
}

/// The newest After Effects' application folder.
pub fn newest_ae() -> Option<PathBuf> {
    newest_of(installed_ae())
}

fn newest_of(installed: Vec<AfterEffects>) -> Option<PathBuf> {
    let there = installed.into_iter().rev().find(AfterEffects::is_there);
    there.map(|ae| ae.app)
}

/// The After Effects of this machine, oldest first: in the folder applications are
/// installed in, and, on Windows, wherever its installer says it put one, or Windows
/// starts one from.
fn installed_ae() -> Vec<AfterEffects> {
    let apps = if cfg!(windows) {
        program_files().join("Adobe")
    } else {
        PathBuf::from("/Applications")
    };
    let mut found = ae_in(&apps);
    found.extend(registry::installed_ae());
    for app in registry::started().filter_map(|command| app_of(&command)) {
        if !found.iter().any(|ae| same(&ae.app, &app)) {
            found.push(AfterEffects::at(app));
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Whether two paths are of the same folder, as they are written.
fn same(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| {
        let text = p.components().collect::<PathBuf>();
        text.to_string_lossy().to_lowercase()
    };
    plain(a) == plain(b)
}

/// The application folder of the After Effects that `command` starts, for a program's own
/// path or a line with one in quotes.
fn app_of(command: &str) -> Option<PathBuf> {
    let program = match command.trim_start().strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => command.trim(),
    };
    let program = Path::new(program);
    let is = |path: &Path, name: &str| {
        path.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    let folder = program.parent().filter(|_| is(program, PROGRAM))?;
    let inner = is(folder, "Support Files");
    Some(if inner { folder.parent()? } else { folder }.to_owned())
}

/// The After Effects in the folder `apps`, oldest first.
fn ae_in(apps: &Path) -> Vec<AfterEffects> {
    let mut found: Vec<_> = std::fs::read_dir(apps)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let app = e.path();
            year_in(app.file_name()?.to_str()?)?;
            Some(AfterEffects::at(app))
        })
        .collect();
    found.sort();
    found
}

/// How an After Effects' application folder is named, before the year.
const NAMED: &str = "Adobe After Effects ";

/// The year in the name of an After Effects' application folder: 2019 of "Adobe After
/// Effects CC 2019", none (0, before all others) of "Adobe After Effects (Beta)".
fn year_in(name: &str) -> Option<u32> {
    let mut words = name.strip_prefix(NAMED)?.split(' ');
    let year = words.find_map(|word| word.get(..4)?.parse().ok());
    Some(year.unwrap_or(0))
}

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

    /// What Windows runs for After Effects: when its name is typed, and for a project. Of a
    /// copy that was not installed there may be no more than these.
    pub fn started() -> impl Iterator<Item = String> {
        const TYPED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\AfterFX.exe";
        // (The value of a key that has no name.)
        let own = |key: &str| {
            let said = [registry::text(key, ""), registry::user_text(key, "")];
            said.into_iter().flatten()
        };
        let kinds = own(r"SOFTWARE\Classes\.aep");
        let opens = kinds
            .flat_map(move |kind| own(&format!(r"SOFTWARE\Classes\{kind}\shell\open\command")));
        own(TYPED).chain(opens)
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

/// A folder After Effects has animation presets (`.ffx`) in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PresetFolder {
    /// "After Effects 2026".
    pub app: String,
    /// The folder.
    pub path: PathBuf,
    /// The user's own (`User Presets` in the documents), not those that come
    /// with the program.
    pub own: bool,
}

/// Where every After Effects of this machine has its animation presets, the
/// newest first: the user's own, then those that come with it.
pub fn ae_preset_folders() -> Vec<PresetFolder> {
    let own = documents().into_iter().map(|d| d.join("Adobe"));
    let mut own: Vec<_> = own.flat_map(|d| user_presets_in(&d)).collect();
    own.sort();
    let own = own.into_iter().rev().map(|(_, folder)| folder);
    own.chain(presets_of(installed_ae())).collect()
}

/// The `Presets` folders of `installed`, the newest first (an uninstalled one
/// can leave its folder behind).
fn presets_of(installed: Vec<AfterEffects>) -> Vec<PresetFolder> {
    let folders = installed.into_iter().rev().map(|ae| PresetFolder {
        app: match ae.year {
            0 => {
                let name = ae.app.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
            year => format!("After Effects {year}"),
        },
        path: ae.program().join("Presets"),
        own: false,
    });
    folders.filter(|f| f.path.is_dir()).collect()
}

/// The names After Effects gives the folder of the user's presets.
const USER_PRESETS: [&str; 2] = ["User Presets", "用户预设"];

/// The user's presets of every version in the folder `adobe` of the documents
/// (`After Effects 2026/User Presets`, `After Effects CC 2019/…`), with what
/// to sort the version by. That After Effects need not be there any more.
fn user_presets_in(adobe: &Path) -> Vec<(Vec<u32>, PresetFolder)> {
    let entries = std::fs::read_dir(adobe).into_iter().flatten().flatten();
    let versions = entries.filter_map(|e| {
        let app = e.file_name().into_string().ok()?;
        let version = app.strip_prefix("After Effects")?.trim();
        // "2026", "CC 2015.3", "CS6"; CS is before CC.
        let number = version.trim_start_matches(|c: char| !c.is_ascii_digit());
        let mut order = vec![u32::from(!version.starts_with("CS"))];
        order.extend(number.split('.').filter_map(|n| n.parse::<u32>().ok()));
        Some((order, app, e.path()))
    });
    let folders = versions.flat_map(|(order, app, path)| {
        USER_PRESETS.map(|name| {
            let (app, path) = (app.clone(), path.join(name));
            (
                order.clone(),
                PresetFolder {
                    app,
                    path,
                    own: true,
                },
            )
        })
    });
    folders.filter(|(_, f)| f.path.is_dir()).collect()
}

/// The user's documents: where the system says they are, and on Windows where
/// they were before they were moved or given to OneDrive (what After Effects
/// wrote there stays).
fn documents() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = bae_platform::dirs::documents_dir().into_iter().collect();
    if cfg!(windows) {
        let places = [
            "USERPROFILE",
            "OneDrive",
            "OneDriveConsumer",
            "OneDriveCommercial",
        ];
        let places = places.into_iter().filter_map(std::env::var_os);
        found.extend(
            places.flat_map(|place| ["Documents", "文档"].map(|name| Path::new(&place).join(name))),
        );
    }
    // (The same folder by another name counts once.)
    let mut seen = std::collections::HashSet::new();
    found.retain(|d| d.canonicalize().is_ok_and(|real| seen.insert(real)));
    found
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

/// Whether AE passes over a folder of that name, which is how users switch plug-ins off.
/// (Tried with AE 26.2.1: `(off)` and `~off` are; `off (1)`, `off)` and `¬off`, which its
/// guide has too, are not.)
fn switched_off(name: &str) -> bool {
    name.starts_with('~') || (name.starts_with('(') && name.ends_with(')'))
}

/// Folders in folders are looked into so deep. (AE's guide says ten; AE 26.2.1 goes on.)
const DEEPEST: usize = 20;

/// What is in a folder and those in it.
#[derive(Default)]
struct Walked {
    /// The plug-in files.
    files: Vec<PathBuf>,
    /// Folders that could not be looked into.
    shut: Vec<Skipped>,
}

fn walk(dir: &Path, depth: usize, out: &mut Walked) {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            if !matches!(e.kind(), NotFound | NotADirectory) {
                out.shut.push(Skipped {
                    path: dir.to_owned(),
                    why: format!("{SHUT}: {e}"),
                });
            }
            return;
        }
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if switched_off(name) {
            continue;
        }
        if is_plugin(&path) {
            out.files.push(path);
        } else if path.is_dir() && depth < DEEPEST && !leads_back(&path) {
            walk(&path, depth + 1, out);
        }
    }
}

/// Whether the folder at `path` is a link to one it is in.
fn leads_back(path: &Path) -> bool {
    path.is_symlink()
        && path.canonicalize().is_ok_and(|to| {
            let here = path.parent().and_then(|p| p.canonicalize().ok());
            here.is_some_and(|here| here.starts_with(&to))
        })
}

/// The plug-in files in `folders`, each once, in the folders' order. Of an After Effects
/// that is not the newest, only what the newest does not come with too.
fn files_in(folders: &[PathBuf], installed: &[AfterEffects]) -> Walked {
    let newest = installed.last();
    let mut seen = std::collections::HashSet::new();
    let mut all = Walked::default();
    for folder in folders {
        let mut walked = Walked::default();
        walk(folder, 0, &mut walked);
        let mut found = walked.files;
        all.shut.extend(walked.shut);
        let older = installed
            .iter()
            .any(|ae| Some(ae) != newest && ae.plug_ins() == *folder);
        if let Some(newest) = newest.filter(|_| older).map(AfterEffects::plug_ins) {
            let again = |file: &PathBuf| {
                let of = file.strip_prefix(folder);
                of.is_ok_and(|of| newest.join(of).exists())
            };
            found.retain(|file| !again(file));
        }
        let new = found.into_iter().filter(|file| seen.insert(file.clone()));
        all.files.extend(new);
    }
    all
}

/// A plug-in file that was found and cannot be used, or a folder that cannot be looked into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// The file or the folder.
    pub path: PathBuf,
    /// The reason, for the log: one of those below, or what the system or the reader says.
    pub why: String,
}

impl std::fmt::Display for Skipped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.why)
    }
}

/// How the reason starts that a folder could not be looked into.
pub const SHUT: &str = "the folder cannot be opened";
/// The reason a file is not used that does not say what it is.
pub const NO_EFFECT: &str = "no PiPL";
/// The reason a plug-in for other computers is not used: Windows' of 32 bits, or a Mac's of
/// the other kind.
pub const NO_CODE: &str = "it has no code for this computer";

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
    /// The same effects in other files, the better first: for when the first does not start.
    pub others: Vec<Installed>,
    /// Why others are not offered.
    pub skipped: Vec<Skipped>,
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

/// Whether a plug-in lies where After Effects has those it comes with: Adobe's, which BAE has
/// itself, and some of others'. (People put more in there; the file says who made it.)
fn with_adobes_own(path: &Path) -> bool {
    let own = ["Effects", "Extensions", "Format", "Keyframe"];
    let mut folders = path.ancestors().skip(1);
    folders.any(|f| {
        own.iter()
            .any(|name| f.ends_with(Path::new("Plug-ins").join(name)))
    })
}

/// Whether plug-in `path` is one that After Effects comes with and Adobe made. The name of an
/// effect does not say it, and on macOS neither does the file's maker alone: both may be left
/// from the sample of the SDK that somebody began with.
pub fn is_adobes(path: &Path) -> bool {
    with_adobes_own(path) && made_by_adobe(path)
}

/// The effects in `folders`, without running any.
pub fn scan(folders: &[PathBuf]) -> Found {
    let installed = installed_ae();
    let Walked { files, shut } = files_in(folders, &installed);
    // (One that was copied here has its plug-ins in a folder like the installed ones.)
    let copied: Vec<PathBuf> = (folders.iter())
        .filter_map(|f| ae_in_folder(f.parent()?))
        .collect();
    let adobe = |path: &Path| {
        (installed.iter()).any(|ae| path.starts_with(&ae.app))
            || copied.iter().any(|ae| path.starts_with(ae))
            || path.components().any(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .starts_with("Adobe After Effects 20")
            })
    };
    let (mut skipped, mut unread, mut general) = (shut, Vec::new(), Vec::new());
    let mut by_name: BTreeMap<String, Vec<Installed>> = BTreeMap::new();
    for path in files {
        if is_cineware(&path) {
            tracing::debug!("{}: BAE does not support Cineware", path.display());
            continue;
        }
        let file = match read_plugin(&path) {
            // (Two hundred of Adobe's have no PiPL: they need not be asked.)
            Ok(f) if f.effects.is_empty() && !(f.by_adobe && with_adobes_own(&path)) => {
                match registers_itself(&path) {
                    Some(_) => {
                        let in_ae = adobe(&path);
                        unread.push((path, in_ae));
                    }
                    None if with_adobes_own(&path) => {}
                    None => skipped.push(Skipped {
                        path,
                        why: NO_EFFECT.to_owned(),
                    }),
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
                let why = e.strip_prefix(&format!("{}: ", path.display()));
                let why = why.unwrap_or(&e).to_owned();
                skipped.push(Skipped { path, why });
                continue;
            }
        };
        let adobes = file.by_adobe && with_adobes_own(&path);
        for (i, d) in file.effects.into_iter().enumerate() {
            let name = d.match_name.as_str().to_owned();
            if d.kind == PluginKind::Aegp
                && d.entry_points.iter().any(|e| e.arch == ARCH)
                && general.last() != Some(&path)
            {
                general.push(path.clone());
            }
            if d.kind != PluginKind::Effect
                || (adobes && name.starts_with("ADBE "))
                || bae_model::effect::left_out(&name).is_some()
            {
                continue;
            }
            if !d.entry_points.iter().any(|e| e.arch == ARCH) {
                skipped.push(Skipped {
                    path: path.clone(),
                    why: format!("{NO_CODE}: {name}"),
                });
                continue;
            }
            let found = Installed {
                path: path.clone(),
                effect: i as u32,
                descriptor: d,
                in_ae: adobe(&path),
            };
            by_name.entry(name).or_default().push(found);
        }
    }
    let (mut effects, mut others) = (Vec::new(), Vec::new());
    for mut copies in by_name.into_values() {
        // (Of the same version they stay as they were found.)
        copies.sort_by_key(|copy| std::cmp::Reverse(copy.descriptor.version));
        let mut copies = copies.into_iter();
        effects.extend(copies.next());
        others.extend(copies);
    }
    Found {
        effects,
        others,
        skipped,
        unread,
        general,
    }
}

#[cfg(test)]
mod preset_tests {
    use super::*;

    /// Every After Effects with a Presets folder, the newest first; one that
    /// was removed but left its folder is passed over.
    #[test]
    fn presets_come_from_every_after_effects_that_has_them() {
        let root = tempfile::tempdir().unwrap();
        assert!(presets_of(ae_in(root.path())).is_empty());
        let inner = if cfg!(windows) {
            r"Support Files\Presets"
        } else {
            "Presets"
        };
        for (app, presets) in [("2025", true), ("2026", true), ("2027", false)] {
            let app = root.path().join(format!("Adobe After Effects {app}"));
            std::fs::create_dir_all(if presets { app.join(inner) } else { app }).unwrap();
        }
        let found = presets_of(ae_in(root.path())).into_iter();
        let found: Vec<_> = found.map(|f| (f.app, f.path)).collect();
        let of = |year: &str| {
            let app = root.path().join(format!("Adobe After Effects {year}"));
            (format!("After Effects {year}"), app.join(inner))
        };
        assert_eq!(found, [of("2026"), of("2025")]);
    }

    /// The user's own presets are in the documents, by version, under a name
    /// in the language of the After Effects that made the folder.
    #[test]
    fn the_users_presets_are_found_for_every_version() {
        let adobe = tempfile::tempdir().unwrap();
        for folder in [
            "After Effects CS6/User Presets",
            "After Effects CC 2015.3/用户预设",
            "After Effects 2026/User Presets",
            "After Effects 2026/User Libraries",
            "After Effects CC 2019/User Presets",
            "After Effects/AE 项目 日志",
            "Premiere Pro/User Presets",
        ] {
            std::fs::create_dir_all(adobe.path().join(folder)).unwrap();
        }
        let mut found = user_presets_in(adobe.path());
        found.sort();
        let found: Vec<_> = found.iter().rev().map(|(_, f)| f.app.as_str()).collect();
        assert_eq!(
            found,
            [
                "After Effects 2026",
                "After Effects CC 2019",
                "After Effects CC 2015.3",
                "After Effects CS6"
            ]
        );
    }

    /// Older ones have "CC" before the year; one without any comes before all others.
    #[test]
    fn the_year_is_in_the_name_of_the_folder() {
        let names = ["2026", "2024 old", "CC 2019", "(Beta)", "CC", "CS6"];
        let years = names.map(|name| year_in(&format!("Adobe After Effects {name}")));
        assert_eq!(years, [2026, 2024, 2019, 0, 0, 0].map(Some));
        assert_eq!(year_in("Adobe Premiere Pro 2026"), None);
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
mod folder_tests {
    use super::*;

    /// A plug-in file of this system, empty.
    #[cfg(any(windows, target_os = "macos"))]
    fn put(path: PathBuf) -> PathBuf {
        if cfg!(windows) {
            let path = path.with_extension("aex");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        } else {
            let path = path.with_extension("plugin");
            std::fs::create_dir_all(&path).unwrap();
            path
        }
    }

    /// What AE 26.2.1 loaded of a plug-in put in folders of these names, and in folders in
    /// each other.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn folders_are_passed_over_as_after_effects_does() {
        let root = tempfile::tempdir().unwrap();
        let deep: PathBuf = (1..=12).map(|n| n.to_string()).collect();
        let names = ["plain", "off (x)", "¬no", "open)", "x(y)z"];
        let mut loaded: Vec<_> = (names.iter())
            .map(|name| put(root.path().join(name).join("P")))
            .chain([put(root.path().join(deep).join("P"))])
            .collect();
        for off in ["(off)", "~tilde", "plain/(off)", "~"] {
            put(root.path().join(off).join("P"));
        }
        let mut found = files_in(&[root.path().to_owned()], &[]).files;
        loaded.sort();
        found.sort();
        assert_eq!(found, loaded);
    }

    /// A copy that no installer wrote down is where Windows starts it from.
    #[test]
    fn the_folder_is_known_from_what_starts_the_program() {
        let copy = Path::new("/d/AE copy");
        for command in [
            r#""/d/AE copy/Support Files/AfterFX.exe" "%1""#,
            "/d/AE copy/Support Files/AfterFX.exe",
            "/d/AE copy/support files/afterfx.EXE",
            r#""/d/AE copy/AfterFX.exe""#,
        ] {
            assert_eq!(app_of(command).as_deref(), Some(copy), "{command}");
        }
        for other in ["", "\"", r#""/x/Photoshop.exe" "%1""#, "AfterFX.com"] {
            assert_eq!(app_of(other), None, "{other}");
        }
        assert!(same(Path::new("/D/Adobe/"), Path::new("/d/adobe")));
        assert!(!same(Path::new("/d/adobe"), Path::new("/d/adobe 2")));
    }

    /// The plug-ins of a copy that has them right in its folder.
    #[cfg(windows)]
    #[test]
    fn a_copy_without_support_files_has_its_plug_ins_beside_the_program() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("Adobe After Effects 2024");
        let glow = put(app.join("Plug-ins/Glow"));
        std::fs::write(app.join("AfterFX.exe"), "").unwrap();
        let ae = ae_in(root.path()).pop().unwrap();
        assert!(ae.is_there());
        assert_eq!(files_in(&[ae.plug_ins()], &[]).files, [glow]);
    }

    /// Plug-ins in a folder with a Chinese name behind a junction, as when they were moved to
    /// another disk; and a folder this user may not look into.
    #[cfg(windows)]
    #[test]
    fn a_junction_is_followed_and_a_folder_that_is_shut_is_said() {
        let run = |program: &str, args: &[&str]| {
            let ran = std::process::Command::new(program).args(args).output();
            let ran = ran.unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success(), "{program} {args:?}: {said}");
        };
        let root = tempfile::tempdir().unwrap();
        put(root.path().join("disk/辉光/Glow"));
        let shut = put(root.path().join("plug-ins/shut/Hidden"));
        let shut = shut.parent().unwrap();
        let [moved, disk, closed] = [
            &root.path().join("plug-ins/moved"),
            &root.path().join("disk"),
            shut,
        ]
        .map(|p| p.display().to_string().replace('/', "\\"));
        run("cmd", &["/c", "mklink", "/J", &moved, &disk]);
        // (Everybody, in any language.)
        run("icacls", &[&closed, "/deny", "*S-1-1-0:(RX)"]);
        let open = std::fs::read_dir(&closed).is_ok();
        let found = files_in(&[root.path().join("plug-ins")], &[]);
        run("icacls", &[&closed, "/remove:d", "*S-1-1-0"]);
        let glow = Path::new(&moved).join("辉光").join("Glow.aex");
        assert_eq!(found.files[0], glow);
        if open {
            // (An administrator who makes backups may look into everything.)
            return;
        }
        assert_eq!(
            (found.files.len(), found.shut.len()),
            (1, 1),
            "{:?}",
            found.shut
        );
        assert_eq!(found.shut[0].path, Path::new(&closed));
        assert!(
            found.shut[0].why.contains("(os error 5)"),
            "{:?}",
            found.shut
        );
    }

    /// A folder that cannot be looked into is said, one that is not there is not.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_that_is_shut_is_said() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        put(root.path().join("shut/P"));
        let shut = root.path().join("shut");
        let allow = |mode| std::fs::set_permissions(&shut, PermissionsExt::from_mode(mode));
        allow(0o000).unwrap();
        let found = files_in(&[root.path().to_owned(), root.path().join("none")], &[]);
        allow(0o755).unwrap();
        assert!(found.files.is_empty());
        let paths: Vec<_> = found.shut.iter().map(|s| &s.path).collect();
        assert_eq!(paths, [&shut]);
        assert!(found.shut[0].why.starts_with(SHUT), "{:?}", found.shut);
    }

    /// Of an older After Effects, what was installed for it alone; nothing twice.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn an_older_after_effects_adds_what_only_it_has() {
        let root = tempfile::tempdir().unwrap();
        let ae = |year: u32| AfterEffects {
            year,
            app: root.path().join(format!("Adobe After Effects {year}")),
        };
        let (old, new) = (ae(2025), ae(2026));
        put(old.plug_ins().join("Effects/Levels"));
        let levels = put(new.plug_ins().join("Effects/Levels"));
        let alone = put(old.plug_ins().join("Vendor/Glow"));
        let mine = root.path().join("mine");
        let own = put(mine.join("Own"));
        let folders = [mine.clone(), new.plug_ins(), old.plug_ins(), mine];
        let found = files_in(&folders, &[old, new]).files;
        assert_eq!(found, [own, levels, alone]);
    }

    #[test]
    fn the_users_scripts_are_those_of_the_newest_version_first() {
        let root = tempfile::tempdir().unwrap();
        for version in ["9.1", "26.2", "26.10", "Scripts", "26.x"] {
            std::fs::create_dir_all(root.path().join(version)).unwrap();
        }
        let at = |v: &str| root.path().join(v).join("Scripts");
        assert_eq!(
            scripts_by_version(root.path()),
            [at("26.10"), at("26.2"), at("9.1")]
        );
    }

    #[test]
    fn what_others_put_into_after_effects_is_told_from_its_own() {
        let plug_ins = Path::new("Adobe After Effects 2026/Support Files/Plug-ins");
        for (file, own) in [
            ("Glow.aex", false),
            ("Vendor/Glow.aex", false),
            ("Vendor/Effects/Glow.aex", false),
            ("Effects/Levels.aex", true),
            ("Effects/deeper/Levels.aex", true),
            ("Format/MP4.aex", true),
        ] {
            assert_eq!(with_adobes_own(&plug_ins.join(file)), own, "{file}");
        }
    }

    /// What an uninstalled After Effects leaves behind is not taken for the newest one.
    #[test]
    fn a_folder_without_the_program_is_no_after_effects() {
        let root = tempfile::tempdir().unwrap();
        for year in ["2025", "2026"] {
            let app = root.path().join(format!("Adobe After Effects {year}"));
            std::fs::create_dir_all(app.join(INNER).join("Plug-ins")).unwrap();
        }
        assert_eq!(newest_of(ae_in(root.path())), None);
        let app = root.path().join("Adobe After Effects 2025");
        let program = match cfg!(windows) {
            true => app.join(INNER).join("AfterFX.exe"),
            false => app.join("Adobe After Effects 2025.app"),
        };
        std::fs::write(program, "").unwrap();
        assert_eq!(newest_of(ae_in(root.path())), Some(app));
    }

    /// A folder linked into itself is looked into once.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_link_back_ends() {
        let root = tempfile::tempdir().unwrap();
        let file = put(root.path().join("a/P"));
        std::os::unix::fs::symlink(root.path(), root.path().join("a/back")).unwrap();
        assert_eq!(files_in(&[root.path().to_owned()], &[]).files, [file]);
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

#[cfg(all(test, any(windows, target_os = "macos")))]
mod adobe_tests {
    use super::*;
    use crate::testing;

    /// Puts an effect named `match_name` at `path` (without what the file's name ends with),
    /// which Adobe made or somebody else.
    fn put(path: &Path, match_name: &str, by_adobe: bool) {
        let name = testing::pascal_bytes(match_name);
        #[cfg(windows)]
        {
            let pipl = testing::pipl_props_windows(&[
                (b"kind", b"TKFe".to_vec()),
                (b"8664", b"EffectMain\0".to_vec()),
                (b"eMNA", name),
            ]);
            let company = if by_adobe { "Adobe" } else { "Somebody" };
            let resources = [("PIPL", pipl), ("#16", testing::version_resource(company))];
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path.with_extension("aex"), testing::dll(&resources)).unwrap();
        }
        #[cfg(target_os = "macos")]
        {
            let path = path.with_extension("plugin");
            let main = testing::pascal_bytes("EffectMain");
            let pipl = testing::pipl_props(&[
                (b"kind", b"eFKT".to_vec()),
                (b"mi64", main.clone()),
                (b"ma64", main),
                (b"eMNA", name),
            ]);
            testing::bundle(&path, &pipl);
            let company = if by_adobe { "adobe" } else { "somebody" };
            let plist = format!("<string>com.{company}.AfterEffects.Effect</string>");
            std::fs::write(path.join("Contents/Info.plist"), plist).unwrap();
        }
    }

    /// An effect that began as one of the SDK's samples has a name like Adobe's own. It is in
    /// BAE wherever it was put, Adobe's own are not: BAE has these itself.
    #[test]
    fn a_name_like_adobes_does_not_hide_an_effect() {
        let root = tempfile::tempdir().unwrap();
        let ae = root.path().join("Adobe After Effects 2026");
        let plug_ins = match cfg!(windows) {
            true => ae.join("Support Files").join("Plug-ins"),
            false => ae.join("Plug-ins"),
        };
        put(&plug_ins.join("Checkout"), "ADBE Checkout", false);
        put(&plug_ins.join("Somebody/Shadow"), "ADBE Shadow", false);
        put(&plug_ins.join("Effects/Skeleton"), "ADBE Skeleton", false);
        put(&plug_ins.join("Effects/Curves"), "ADBE CurvesCustom", true);
        let found = scan(std::slice::from_ref(&plug_ins));
        let names = |found: &Found| -> Vec<String> {
            let name = |e: &Installed| e.descriptor.match_name.as_str().to_owned();
            found.effects.iter().map(name).collect()
        };
        assert_eq!(
            names(&found),
            ["ADBE Checkout", "ADBE Shadow", "ADBE Skeleton"]
        );
        assert!(found.skipped.is_empty(), "{:?}", found.skipped);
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
            others,
            skipped,
            ..
        } = scan(std::slice::from_ref(&root));
        let others: Vec<_> = others.iter().map(|o| o.path.file_stem()).collect();
        assert_eq!(
            others,
            [Some(std::ffi::OsStr::new("Glow"))],
            "for when the newer one fails"
        );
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

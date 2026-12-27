//! Per-user application directories and plugin search paths.
//!
//! | Purpose | macOS | Windows | Linux |
//! |---|---|---|---|
//! | config (settings) | `~/Library/Application Support/BAE` | `%APPDATA%\BAE` | `$XDG_CONFIG_HOME/bae` |
//! | data | `~/Library/Application Support/BAE` | `%LOCALAPPDATA%\BAE` | `$XDG_DATA_HOME/bae` |
//! | state (window layout, recent files) | `…/Application Support/BAE/State` | `%LOCALAPPDATA%\BAE\State` | `$XDG_STATE_HOME/bae` |
//! | cache | `~/Library/Caches/BAE` | `%LOCALAPPDATA%\BAE\Cache` | `$XDG_CACHE_HOME/bae` |
//! | logs | `~/Library/Logs/BAE` | `%LOCALAPPDATA%\BAE\Logs` | `$XDG_STATE_HOME/bae/logs` |
//! | crash reports | `<logs>/Crashes` | `<logs>\Crashes` | `<logs>/crashes` |
//! | user plugins | `<data>/Plug-ins` | `%LOCALAPPDATA%\BAE\Plug-ins` | `<data>/plugins` |
//! | system plugins | `/Library/Application Support/BAE/Plug-ins` | `%CommonProgramFiles%\BAE\Plug-ins` | `/usr/lib/bae/plugins` |
//! | bundled plugins | `BAE.app/Contents/PlugIns` | `<exe dir>\Plug-ins` | `<exe dir>/plugins` |
//!
//! That is BAE's. BAI, BPR and BPS, opened on their own, have folders of their own named
//! after them, next to BAE's. They use BAE's plug-ins, and read and write there what a
//! user should not have to set in each program ([`AppDirs::common_config`]).
//!
//! Setting `BAE_HOME=<dir>` puts everything under `<dir>` (portable installs, tests,
//! CI); BAI, BPR and BPS use `<dir>/bai`, `<dir>/bpr` and `<dir>/bps`. Project-local plugins (`<project>/plugins`) are resolved by the plugin host.

use std::io;
use std::path::{Path, PathBuf};

use crate::Product;

/// The user's videos folder: the Videos known folder on Windows
/// (`FOLDERID_Videos`, wherever the user moved it), `~/Movies` on macOS,
/// `$XDG_VIDEOS_DIR` on Linux. `None` when the system has none.
pub fn videos_dir() -> Option<PathBuf> {
    directories::UserDirs::new()?
        .video_dir()
        .map(Path::to_path_buf)
}

/// The user's home folder.
pub fn home_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf())
}

/// The user's desktop folder (`~/Desktop`, the Desktop known folder on Windows).
pub fn desktop_dir() -> Option<PathBuf> {
    directories::UserDirs::new()?
        .desktop_dir()
        .map(Path::to_path_buf)
}

/// The user's documents folder (`~/Documents`, the Documents known folder on Windows).
pub fn documents_dir() -> Option<PathBuf> {
    directories::UserDirs::new()?
        .document_dir()
        .map(Path::to_path_buf)
}

/// Where applications keep the user's settings: `~/Library/Application
/// Support` on macOS, `%APPDATA%` on Windows, `$XDG_CONFIG_HOME` on Linux.
pub fn user_config_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.config_dir().to_path_buf())
}

/// Environment variable that relocates every directory under one root.
pub const HOME_ENV: &str = "BAE_HOME";

/// Where a plugin directory comes from. Search order is
/// project → user → system → bundled (project directories are added by the host).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginScope {
    /// Installed for the current user.
    User,
    /// Installed for all users (requires administrator rights to write).
    System,
    /// Shipped inside the application bundle / install directory.
    Bundled,
}

/// A plugin search directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDir {
    /// Directory path (may not exist).
    pub path: PathBuf,
    /// Scope of plugins found there.
    pub scope: PluginScope,
}

/// A folder BAE has for what the user adds ([`AppDirs::own_folders`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnFolder {
    /// Plug-ins, those made for BAE and those made for After Effects.
    PlugIns,
    /// Scripts, with `ScriptUI Panels` in it.
    Scripts,
}

/// What the folders of a program are called.
struct Names {
    /// Among those of other applications: `BPR`.
    name: String,
    /// Under [`HOME_ENV`], and on Linux: `bpr`.
    small: String,
}

impl Names {
    /// Those of `product`. A `trial` has others than the program will have: when that is
    /// released, it starts afresh.
    fn of(product: &Product, trial: bool) -> Self {
        let [name, small] = match trial {
            true => [" Trial", "-trial"],
            false => ["", ""],
        };
        Names {
            name: format!("{}{name}", product.name),
            small: format!("{}{small}", product.binary),
        }
    }
}

/// Errors resolving directories.
#[derive(Debug, thiserror::Error)]
pub enum DirsError {
    /// The user's home directory could not be determined.
    #[error("cannot determine the user's home directory; set {HOME_ENV} to choose a location")]
    NoHome,
}

/// Resolved application directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    /// Settings files (roaming on Windows).
    pub config: PathBuf,
    /// Persistent application data.
    pub data: PathBuf,
    /// Machine-local UI state (window geometry, recent files, lock files).
    pub state: PathBuf,
    /// Disposable caches (shader cache, thumbnails, proxies).
    pub cache: PathBuf,
    /// Session log files.
    pub logs: PathBuf,
    /// Crash reports written by the panic hook.
    pub crash_reports: PathBuf,
    /// Per-user plugin directory.
    pub user_plugins: PathBuf,
    /// System-wide plugin directory, if the platform has one.
    pub system_plugins: Option<PathBuf>,
    /// Plugins shipped with the application, if the executable location is known.
    pub bundled_plugins: Option<PathBuf>,
    /// Settings the programs have in common: BAE's [`Self::config`], also when BAE is not
    /// installed.
    pub common_config: PathBuf,
    /// Machine-local state the programs have in common (where footage is on this
    /// computer): BAE's [`Self::state`].
    pub common_state: PathBuf,
    /// `true` when relocated through [`HOME_ENV`] or [`AppDirs::under_root`].
    pub portable: bool,
}

impl AppDirs {
    /// Resolves the platform directories, honoring [`HOME_ENV`].
    pub fn resolve() -> Result<Self, DirsError> {
        if let Some(root) = std::env::var_os(HOME_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::under_root(PathBuf::from(root)));
        }
        let base = directories::BaseDirs::new().ok_or(DirsError::NoHome)?;
        let trial = crate::trial().is_some();
        Ok(
            Self::from_base(&base, &Names::of(&crate::BAE, false)).for_product(
                crate::product(),
                trial,
                |names| Self::from_base(&base, names),
            ),
        )
    }

    /// BAE's folders (`self`) as `product` uses them: its own, but BAE's plug-ins and
    /// what the programs have in common. A `trial` has nothing in common with the others, and
    /// only looks for plug-ins there.
    fn for_product(
        self,
        product: &Product,
        trial: bool,
        named: impl FnOnce(&Names) -> Self,
    ) -> Self {
        if *product == crate::BAE {
            return self;
        }
        let own = named(&Names::of(product, trial));
        let common = |bae, own| if trial { own } else { bae };
        Self {
            user_plugins: self.user_plugins,
            system_plugins: self.system_plugins,
            common_config: common(self.common_config, own.common_config),
            common_state: common(self.common_state, own.common_state),
            ..own
        }
    }

    /// Puts every directory under `root` (portable mode / tests).
    pub fn under_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let trial = crate::trial().is_some();
        Self::rooted(&root).for_product(crate::product(), trial, |names| {
            Self::rooted(&root.join(&names.small))
        })
    }

    fn rooted(root: &Path) -> Self {
        let logs = root.join("logs");
        Self {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            common_config: root.join("config"),
            common_state: root.join("state"),
            cache: root.join("cache"),
            crash_reports: logs.join("crashes"),
            logs,
            user_plugins: root.join("plugins"),
            system_plugins: None,
            bundled_plugins: bundled_plugins_dir(),
            portable: true,
        }
    }

    #[cfg(target_os = "macos")]
    fn from_base(base: &directories::BaseDirs, names: &Names) -> Self {
        let support = base.data_dir().join(&names.name); // ~/Library/Application Support/BAE
        let logs = base.home_dir().join("Library/Logs").join(&names.name);
        Self {
            config: support.clone(),
            data: support.clone(),
            state: support.join("State"),
            common_config: support.clone(),
            common_state: support.join("State"),
            cache: base.cache_dir().join(&names.name),
            crash_reports: logs.join("Crashes"),
            logs,
            user_plugins: support.join("Plug-ins"),
            system_plugins: Some(PathBuf::from("/Library/Application Support/BAE/Plug-ins")),
            bundled_plugins: bundled_plugins_dir(),
            portable: false,
        }
    }

    #[cfg(windows)]
    fn from_base(base: &directories::BaseDirs, names: &Names) -> Self {
        let roaming = base.config_dir().join(&names.name); // %APPDATA%\BAE
        let local = base.data_local_dir().join(&names.name); // %LOCALAPPDATA%\BAE
        let logs = local.join("Logs");
        let system_plugins = std::env::var_os("CommonProgramFiles")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join(&names.name).join("Plug-ins"));
        Self {
            common_config: roaming.clone(),
            common_state: local.join("State"),
            config: roaming,
            data: local.clone(),
            state: local.join("State"),
            cache: local.join("Cache"),
            crash_reports: logs.join("Crashes"),
            logs,
            user_plugins: local.join("Plug-ins"),
            system_plugins,
            bundled_plugins: bundled_plugins_dir(),
            portable: false,
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn from_base(base: &directories::BaseDirs, names: &Names) -> Self {
        let name = &names.small;
        let data = base.data_dir().join(name);
        let state = base
            .state_dir()
            .map(|dir| dir.join(name))
            .unwrap_or_else(|| data.join("state"));
        let logs = state.join("logs");
        Self {
            config: base.config_dir().join(name),
            common_config: base.config_dir().join(name),
            common_state: state.clone(),
            data: data.clone(),
            cache: base.cache_dir().join(name),
            crash_reports: logs.join("crashes"),
            logs,
            state,
            user_plugins: data.join("plugins"),
            system_plugins: Some(PathBuf::from("/usr/lib/bae/plugins")),
            bundled_plugins: bundled_plugins_dir(),
            portable: false,
        }
    }

    /// Creates the writable directories (config, data, state, cache, logs, crash
    /// reports, user plugins). System and bundled directories are never created.
    pub fn create_all(&self) -> io::Result<()> {
        for dir in [
            &self.config,
            &self.data,
            &self.state,
            &self.common_config,
            &self.common_state,
            &self.cache,
            &self.logs,
            &self.crash_reports,
            &self.data.join("Scripts"),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        // (A pack to try leaves BAE's alone.)
        if crate::trial().is_none() || *crate::product() == crate::BAE {
            std::fs::create_dir_all(&self.user_plugins)?;
        }
        Ok(())
    }

    /// Deletes what BAE 0.2.3 and older kept of projects in the cache folder to open them faster,
    /// on a thread of its own: reading the project is as fast now. An older version that runs
    /// meanwhile reads the project, too, when its copy is gone.
    pub fn delete_old_caches(&self) {
        let mirrors = self.cache.join("mirrors");
        // Without a thread they stay until the next start.
        _ = std::thread::Builder::new()
            .name("old caches".into())
            .spawn(move || delete_mirrors(&mirrors));
    }

    /// Plugin search directories in priority order (user → system → bundled).
    /// Project-local directories are prepended by the plugin host.
    pub fn plugin_dirs(&self) -> Vec<PluginDir> {
        let mut dirs = vec![PluginDir {
            path: self.user_plugins.clone(),
            scope: PluginScope::User,
        }];
        if let Some(path) = &self.system_plugins {
            dirs.push(PluginDir {
                path: path.clone(),
                scope: PluginScope::System,
            });
        }
        if let Some(path) = &self.bundled_plugins {
            dirs.push(PluginDir {
                path: path.clone(),
                scope: PluginScope::Bundled,
            });
        }
        dirs
    }

    /// Where BAE looks for what the user adds, whether the folders are there or not: beside
    /// the program (not in a Mac application, which nothing may be put into), the user's own,
    /// and the one for everybody on this computer.
    pub fn own_folders(&self, what: OwnFolder) -> Vec<PathBuf> {
        let beside = self.bundled_plugins.as_ref();
        let beside = beside.filter(|p| !p.ends_with("Contents/PlugIns"));
        let all = [
            beside,
            Some(&self.user_plugins),
            self.system_plugins.as_ref(),
        ];
        let all = all.into_iter().flatten();
        match what {
            OwnFolder::PlugIns => all.cloned().collect(),
            OwnFolder::Scripts => all
                .map(|p| match *p == self.user_plugins {
                    true => self.data.join("Scripts"),
                    false => p.with_file_name("Scripts"),
                })
                .collect(),
        }
    }

    /// Path of a settings file in [`Self::config`].
    pub fn config_file(&self, name: &str) -> PathBuf {
        self.config.join(name)
    }

    /// Path of a state file in [`Self::state`].
    pub fn state_file(&self, name: &str) -> PathBuf {
        self.state.join(name)
    }
}

/// `BAE.app/Contents/PlugIns` when running from a macOS bundle, otherwise a
/// `Plug-ins` (`plugins` on Linux) directory next to the executable.
fn bundled_plugins_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    Some(bundled_plugins_for(exe_dir))
}

fn bundled_plugins_for(exe_dir: &Path) -> PathBuf {
    if cfg!(target_os = "macos")
        && exe_dir.ends_with("Contents/MacOS")
        && let Some(contents) = exe_dir.parent()
    {
        return contents.join("PlugIns");
    }
    if cfg!(any(target_os = "macos", windows)) {
        exe_dir.join("Plug-ins")
    } else {
        exe_dir.join("plugins")
    }
}

/// Deletes the files in `folder` with a name BAE gave them, and the folder if nothing is left.
/// Does not follow links. What cannot be deleted stays.
fn delete_mirrors(folder: &Path) {
    if !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        // (A link's type is that of the link.)
        if name.to_str().is_some_and(is_mirror) && entry.file_type().is_ok_and(|t| t.is_file()) {
            _ = std::fs::remove_file(entry.path());
        }
    }
    // (It has to be empty.)
    _ = std::fs::remove_dir(folder);
}

/// `<32 hex digits>.json`, and `<32 hex digits>.<process>.tmp` until it was written.
fn is_mirror(name: &str) -> bool {
    let Some((project, kind)) = name.split_once('.') else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    project.len() == 32
        && project
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && (kind == "json" || kind.strip_suffix(".tmp").is_some_and(digits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_copies_of_projects_are_deleted_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("mirrors");
        let hash = "0123456789abcdef0123456789abcdef";
        // Not there: nothing happens.
        delete_mirrors(&folder);

        let ours = [format!("{hash}.json"), format!("{hash}.4711.tmp")];
        let others = [
            "notes.json".to_owned(),
            format!("{hash}.json.bak"),
            format!("{hash}.tmp"),
            format!("{hash}.x.tmp"),
            format!("{}.json", &hash[1..]),
            // (Not the same name in capitals: on many disks that is the same file.)
            format!("A{}.json", hash[1..].to_uppercase()),
        ];
        std::fs::create_dir(&folder).unwrap();
        for name in ours.iter().chain(&others) {
            std::fs::write(folder.join(name), "{}").unwrap();
        }
        // A folder with such a name, and one of ours in it.
        let inner = folder.join(format!("f{}.json", &hash[1..]));
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(inner.join(&ours[0]), "{}").unwrap();
        delete_mirrors(&folder);
        assert!(ours.iter().all(|name| !folder.join(name).exists()));
        assert!(others.iter().all(|name| folder.join(name).exists()));
        assert!(inner.join(&ours[0]).exists());

        // The folder goes when nothing is left in it.
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join(&ours[0]), "{}").unwrap();
        delete_mirrors(&folder);
        assert!(!folder.exists());
    }

    /// Neither a file with our name that is a link, nor the folder when it is one.
    #[cfg(unix)]
    #[test]
    fn deleting_old_copies_follows_no_links() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let name = "0123456789abcdef0123456789abcdef.json";
        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join(name), "{}").unwrap();

        let folder = root.path().join("mirrors");
        symlink(&elsewhere, &folder).unwrap();
        delete_mirrors(&folder);
        assert!(folder.is_symlink() && elsewhere.join(name).exists());

        std::fs::remove_file(&folder).unwrap();
        std::fs::create_dir(&folder).unwrap();
        symlink(elsewhere.join(name), folder.join(name)).unwrap();
        delete_mirrors(&folder);
        assert!(folder.join(name).is_symlink() && elsewhere.join(name).exists());
    }

    /// Beside the program, the user's, everybody's; a Mac application has none in it.
    #[test]
    fn what_the_user_adds_has_folders_of_its_own() {
        let mut dirs = AppDirs::under_root("/root");
        dirs.system_plugins = Some("/all/BAE/Plug-ins".into());
        let folders = |dirs: &AppDirs, what| {
            let folders = dirs.own_folders(what);
            folders
                .iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>()
        };
        dirs.bundled_plugins = Some(Path::new("/app/Plug-ins").to_owned());
        assert_eq!(
            folders(&dirs, OwnFolder::PlugIns),
            ["/app/Plug-ins", "/root/plugins", "/all/BAE/Plug-ins"]
        );
        assert_eq!(
            folders(&dirs, OwnFolder::Scripts),
            ["/app/Scripts", "/root/data/Scripts", "/all/BAE/Scripts"]
        );
        dirs.bundled_plugins = Some(Path::new("/BAE.app/Contents/PlugIns").to_owned());
        assert_eq!(folders(&dirs, OwnFolder::Scripts).len(), 2);
        assert_eq!(folders(&dirs, OwnFolder::PlugIns)[0], "/root/plugins");
    }

    #[test]
    fn under_root_is_self_contained() {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under_root(root.path());
        assert!(dirs.portable);
        for dir in [
            &dirs.config,
            &dirs.data,
            &dirs.state,
            &dirs.cache,
            &dirs.logs,
        ] {
            assert!(dir.starts_with(root.path()), "{dir:?}");
        }
        dirs.create_all().unwrap();
        assert!(dirs.crash_reports.is_dir());
        assert!(dirs.user_plugins.is_dir());
        assert!(
            dirs.own_folders(OwnFolder::Scripts)
                .iter()
                .any(|f| f.is_dir())
        );
        assert_eq!(dirs.plugin_dirs()[0].scope, PluginScope::User);
        assert_eq!(
            dirs.config_file("settings.json"),
            dirs.config.join("settings.json")
        );
    }

    /// BAI's own folders, BAE's plug-ins and common settings.
    #[test]
    fn a_pack_on_its_own_keeps_to_its_folders() {
        let root = Path::new("home");
        let bae = AppDirs::rooted(root);
        let made = |p: &Product, trial| {
            AppDirs::rooted(root)
                .for_product(p, trial, |names| AppDirs::rooted(&root.join(&names.small)))
        };
        let of = |p: &Product| made(p, false);
        assert_eq!(of(&crate::BAE), bae);
        let bai = of(&crate::BAI);
        assert_eq!(bai.config, root.join("bai/config"));
        assert_eq!(bai.state, root.join("bai/state"));
        assert_ne!(bai.logs, bae.logs);
        assert_ne!(bai.cache, bae.cache);
        assert_eq!(bai.user_plugins, bae.user_plugins);
        assert_eq!(bai.common_config, bae.config);
        assert_eq!(bai.common_state, bae.state);

        // One to try writes nothing where another program has something, its own later self too.
        let trial = made(&crate::BAI, true);
        let folders = |dirs: &AppDirs| {
            [
                &dirs.config,
                &dirs.data,
                &dirs.state,
                &dirs.common_config,
                &dirs.common_state,
                &dirs.cache,
                &dirs.logs,
                &dirs.crash_reports,
            ]
            .map(PathBuf::clone)
        };
        for folder in folders(&trial) {
            assert!(folder.starts_with(root.join("bai-trial")), "{folder:?}");
            assert!(!folders(&bai).contains(&folder));
        }
        assert_eq!(trial.user_plugins, bae.user_plugins);
    }

    #[test]
    fn platform_dirs_resolve_without_env() {
        // Only meaningful when BAE_HOME is unset in the test environment.
        if std::env::var_os(HOME_ENV).is_some() {
            return;
        }
        let dirs = AppDirs::resolve().unwrap();
        assert!(!dirs.portable);
        assert!(dirs.logs.is_absolute());
        assert!(dirs.system_plugins.is_some());
        let scopes: Vec<_> = dirs.plugin_dirs().iter().map(|d| d.scope).collect();
        assert_eq!(&scopes[..2], &[PluginScope::User, PluginScope::System]);
    }

    #[test]
    fn bundle_layout_on_macos() {
        let dir = bundled_plugins_for(Path::new("/Applications/BAE.app/Contents/MacOS"));
        if cfg!(target_os = "macos") {
            assert_eq!(dir, Path::new("/Applications/BAE.app/Contents/PlugIns"));
        }
        let plain = bundled_plugins_for(Path::new("/opt/bae/bin"));
        assert!(plain.starts_with("/opt/bae/bin"));
    }
}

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
//! Setting `BAE_HOME=<dir>` puts everything under `<dir>` (portable installs, tests,
//! CI). Project-local plugins (`<project>/plugins`) are resolved by the plugin host.

use std::io;
use std::path::{Path, PathBuf};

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
        Ok(Self::from_base(&base))
    }

    /// Puts every directory under `root` (portable mode / tests).
    pub fn under_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let logs = root.join("logs");
        Self {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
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
    fn from_base(base: &directories::BaseDirs) -> Self {
        let support = base.data_dir().join(crate::APP_NAME); // ~/Library/Application Support/BAE
        let logs = base.home_dir().join("Library/Logs").join(crate::APP_NAME);
        Self {
            config: support.clone(),
            data: support.clone(),
            state: support.join("State"),
            cache: base.cache_dir().join(crate::APP_NAME),
            crash_reports: logs.join("Crashes"),
            logs,
            user_plugins: support.join("Plug-ins"),
            system_plugins: Some(PathBuf::from("/Library/Application Support/BAE/Plug-ins")),
            bundled_plugins: bundled_plugins_dir(),
            portable: false,
        }
    }

    #[cfg(windows)]
    fn from_base(base: &directories::BaseDirs) -> Self {
        let roaming = base.config_dir().join(crate::APP_NAME); // %APPDATA%\BAE
        let local = base.data_local_dir().join(crate::APP_NAME); // %LOCALAPPDATA%\BAE
        let logs = local.join("Logs");
        let system_plugins = std::env::var_os("CommonProgramFiles")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join(crate::APP_NAME).join("Plug-ins"));
        Self {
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
    fn from_base(base: &directories::BaseDirs) -> Self {
        let name = crate::BINARY_NAME;
        let data = base.data_dir().join(name);
        let state = base
            .state_dir()
            .map(|dir| dir.join(name))
            .unwrap_or_else(|| data.join("state"));
        let logs = state.join("logs");
        Self {
            config: base.config_dir().join(name),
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
            &self.cache,
            &self.logs,
            &self.crash_reports,
            &self.user_plugins,
        ] {
            std::fs::create_dir_all(dir)?;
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
            // (Other digits, too: on Windows and macOS capitals alone are the same file.)
            "FEDCBA9876543210FEDCBA9876543210.json".to_owned(),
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
        assert_eq!(dirs.plugin_dirs()[0].scope, PluginScope::User);
        assert_eq!(
            dirs.config_file("settings.json"),
            dirs.config.join("settings.json")
        );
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

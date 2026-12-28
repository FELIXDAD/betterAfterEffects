//! Installed AE effects into BAE's effect registries (spec §4.1): found in
//! AE's plug-in folders, described once in a runner (their parameters,
//! cached per file until it changes), registered like BAE's own effects. An
//! effect BAE implements itself keeps BAE's implementation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::UNIX_EPOCH;

use bae_aex_host::general::{General, InstalledEffect};
use bae_aex_host::ipc::{CLOSED, EffectInfo, NO_RUNNER, Runner, RunnerError, TOO_MUCH_MEMORY};
pub use bae_aex_host::ipc::{NOT_HERE, NOT_PROVIDED};
use bae_aex_host::model::effect_def;
use bae_aex_host::pipl::{MatchName, PluginDescriptor};
use bae_aex_host::scan::{Found, Installed, NO_CODE, NO_EFFECT, SHUT, is_adobes, scan};
use bae_app::Owner;
use bae_plugin::{AppEffectRegistries, Notice, NoticeKind, Notices};
use bae_render::effect::registry_id;
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};

use crate::effect::{AexEffect, Ours, Plugin};

/// Owner and plug-in id of every AE effect in the registries.
pub const OWNER: &str = bae_aex_host::model::COMPAT_PLUGIN_ID;

/// What a plug-in file's effects set up, as of the file's stamp.
#[derive(Clone, Serialize, Deserialize)]
struct CachedFile {
    stamp: (u64, u64),
    effects: Vec<Result<EffectInfo, String>>,
}

impl CachedFile {
    /// Why the file's effects were not there, if none of `effects` was: it did not start.
    fn failed(&self, effects: &[Installed]) -> Option<&str> {
        let of = |e: &Installed| {
            let own = self.effects.get(e.effect as usize);
            // (One that could not be described has one error for all.)
            own.or(self.effects.first().filter(|r| r.is_err()))
        };
        let mut found = effects.iter().filter_map(of);
        let first = found.next()?.as_ref().err()?;
        found.all(Result::is_err).then_some(first)
    }

    /// Whether this is still to be believed of `effects`. A plug-in that did not start is tried
    /// again when BAE is started or searches `again`: what it lacked may be there now. Only
    /// when the user has BAE search, where trying it anew cannot help by itself or does harm.
    fn stands(&self, effects: &[Installed], again: bool) -> bool {
        let known = [NOT_PROVIDED, CLOSED, TOO_MUCH_MEMORY];
        let failed = self.failed(effects);
        failed.is_none_or(|why| !again && known.iter().any(|text| why.contains(text)))
    }
}

/// How many starts in a row a plug-in file may crash the runner when its
/// effects are read before BAE stops trying, until the file or BAE (the
/// runner) changes.
const CRASHES_BEFORE_GIVING_UP: u32 = 3;

/// A plug-in file that crashed the runner when its effects were read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Crashes {
    /// The file's stamp then.
    stamp: (u64, u64),
    /// The runner build that crashed.
    runner: (u64, u64),
    /// Starts in a row it crashed in (each reads it twice).
    times: u32,
}

/// What a description holds and how the runner gets it. Raise it when either
/// changes: every installed plug-in is read again then, which takes a minute
/// and more with a few hundred of them, at the user's next start. 2: a
/// parameter that repeats an id has AE's for it.
const DESCRIPTION_FORMAT: u32 = 2;

/// The descriptions of the installed plug-ins, kept from one BAE build to the
/// next while [`DESCRIPTION_FORMAT`] stays.
#[derive(Serialize, Deserialize)]
struct Cache {
    #[serde(skip)]
    changed: bool,
    #[serde(default)]
    format: u32,
    runner: (u64, u64),
    /// What each file's effects set up. A crash is not kept here: it is
    /// tried again ([`Cache::crashes`]).
    files: BTreeMap<PathBuf, CachedFile>,
    /// Plug-in files that crashed the runner when described: tried again
    /// at the next start, until [`CRASHES_BEFORE_GIVING_UP`] starts in a
    /// row crashed; then not until the file or the runner changes. (The
    /// `crashed` of earlier caches, never tried again, is left behind.)
    #[serde(default)]
    crashes: BTreeMap<PathBuf, Crashes>,
    /// Plug-in files macOS kept from running when described, and their
    /// quarantine value then: not described again until it changes (the
    /// user allows it).
    #[serde(default)]
    blocked: BTreeMap<PathBuf, String>,
    /// The general plug-ins there were: an effect that did not start for want of a suite is
    /// read again when they are others.
    #[serde(default)]
    general: BTreeMap<PathBuf, GeneralFile>,
}

/// A general plug-in's file.
#[derive(Clone, Serialize, Deserialize)]
struct GeneralFile {
    stamp: (u64, u64),
    /// The names of suites in it, once it was read ([`General::names`]).
    names: Option<Vec<String>>,
}

/// A `com.apple.quarantine` value macOS does not let run: the user has
/// not allowed the downloaded file yet (flag 0x40).
#[cfg(any(target_os = "macos", test))]
fn quarantine_blocks(value: &str) -> bool {
    value
        .split(';')
        .next()
        .and_then(|flags| u32::from_str_radix(flags, 16).ok())
        .is_some_and(|flags| flags & 0x40 == 0)
}

/// The quarantine value of a plug-in macOS does not let run yet.
#[cfg(target_os = "macos")]
fn blocked_quarantine(path: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut buf = [0u8; 256];
    // SAFETY: NUL-terminated path and name; `buf` holds `buf.len()` bytes.
    let n = unsafe {
        libc::getxattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            0,
            0,
        )
    };
    let value = std::str::from_utf8(buf.get(..usize::try_from(n).ok()?)?).ok()?;
    quarantine_blocks(value).then(|| value.to_owned())
}

#[cfg(not(target_os = "macos"))]
fn blocked_quarantine(_: &Path) -> Option<String> {
    None
}

const BLOCKED: &str = "macOS is blocking it";
const CRASHED: &str = "it crashed BAE's plug-in runner when its effects were read";
const GAVE_UP: &str = "it crashed BAE's plug-in runner each of the last";

/// The causes this catalog knows for a plug-in file that is not loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotLoaded<'a> {
    /// macOS keeps it from running.
    Blocked,
    /// It crashed when its effects were read; tried again at the next start.
    Crashed,
    /// It did so at each of the last starts; not tried again.
    GaveUp,
    /// It did not start, after it asked for these suites, which BAE does not
    /// have.
    Lacks(&'a str),
    /// BAE's own program that runs plug-ins is not there or does not start.
    Runner,
    /// These libraries of Microsoft's, which it was made with, are not on this computer.
    Runtime(&'a str),
    /// These libraries are not there: files that belong to it, or of another program's.
    Files(&'a str),
    /// It wants something newer of a library than there is.
    Outdated,
    /// It is for other computers: of 32 bits, or for another processor.
    OtherComputer,
    /// The system or an antivirus program does not let it run.
    Forbidden,
    /// It may not be read, or its folder.
    NoAccess,
    /// The user closed the window it asked something in: to sign in, for its licence.
    Closed,
    /// There is no effect in it, as far as it can be read.
    NoEffect,
    /// It started and gave up; what it says of that, or the number of the error.
    Refused(&'a str),
}

/// What Microsoft's runtime libraries for programs in C++ are called, before their versions.
const RUNTIME: [&str; 9] = [
    "msvcp",
    "msvcr",
    "vcruntime",
    "concrt",
    "vccorlib",
    "vcomp",
    "mfc",
    "ucrtbase",
    "api-ms-win-crt",
];

impl<'a> NotLoaded<'a> {
    /// The cause a load failure's notice gives in its `detail`, for a text in
    /// the user's language.
    pub fn of(detail: &'a str) -> Option<Self> {
        if let Some((_, suites)) = detail.split_once(NOT_PROVIDED) {
            return Some(NotLoaded::Lacks(suites));
        }
        if let Some((_, files)) = detail.split_once(NOT_HERE) {
            let of_microsoft = |file: &str| {
                let file = file.to_ascii_lowercase();
                RUNTIME.iter().any(|name| file.starts_with(name))
            };
            return Some(match files.split(", ").all(of_microsoft) {
                true => NotLoaded::Runtime(files),
                false => NotLoaded::Files(files),
            });
        }
        let known = [
            (BLOCKED, NotLoaded::Blocked),
            (CRASHED, NotLoaded::Crashed),
            (GAVE_UP, NotLoaded::GaveUp),
            (NO_RUNNER, NotLoaded::Runner),
            (NO_CODE, NotLoaded::OtherComputer),
            (NO_EFFECT, NotLoaded::NoEffect),
            (CLOSED, NotLoaded::Closed),
        ];
        known
            .into_iter()
            .find_map(|(text, cause)| detail.contains(text).then_some(cause))
            .or_else(|| Self::of_the_system(detail))
            .or_else(|| {
                // ("GLOBAL_SETUP failed (513): what it says")
                let (_, said) = detail.split_once(" failed (")?;
                let (code, said) = said.split_once(')')?;
                code.parse::<i32>().ok()?;
                let said = said.trim_start_matches(':').trim();
                Some(NotLoaded::Refused(if said.is_empty() {
                    code
                } else {
                    said
                }))
            })
    }

    /// Whether the system did not even load it: none of its code ran, and to try it again takes
    /// no time.
    fn is_the_systems(&self) -> bool {
        use NotLoaded as N;
        matches!(
            self,
            N::Runner | N::Runtime(_) | N::Files(_) | N::Outdated | N::Forbidden | N::NoAccess
        )
    }

    /// What the number says that Windows gave for an error.
    fn of_the_system(detail: &str) -> Option<Self> {
        let (_, code) = detail.rsplit_once("(os error ")?;
        let code: u32 = code.split_once(')')?.0.parse().ok()?;
        match (cfg!(windows), code) {
            // Access denied; used by another program alone.
            (true, 5 | 32) | (false, 1 | 13) => Some(NotLoaded::NoAccess),
            // A function that a library it needs does not have (not one of its own).
            (true, 127) if detail.contains("LoadLibrary") => Some(NotLoaded::Outdated),
            (true, 193 | 216) => Some(NotLoaded::OtherComputer),
            // A virus; an administrator's rule; the signature; Smart App Control.
            (true, 225 | 226 | 577 | 1260 | 4551) => Some(NotLoaded::Forbidden),
            _ if detail.contains(SHUT) => Some(NotLoaded::NoAccess),
            _ => None,
        }
    }
}

/// A plug-in that was found and is not used, or a folder that could not be looked into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unused {
    pub path: PathBuf,
    /// As the log has it: [`NotLoaded::of`] knows the usual ones.
    pub why: String,
}

impl Unused {
    /// The file's or folder's name.
    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// The notice that it could not be loaded.
    pub(crate) fn notice(&self) -> Notice {
        Notice {
            kind: NoticeKind::LoadFailed,
            plugin: self.name(),
            detail: self.why.clone(),
        }
    }
}

/// Why a plug-in macOS keeps from running is not loaded, and what to do.
fn blocked_message(path: &Path) -> String {
    format!(
        "{0}: {BLOCKED} (it was downloaded and has not been allowed to run): allow it in System Settings > Privacy & Security, or remove its quarantine with xattr -dr com.apple.quarantine \"{0}\", then restart BAE",
        path.display()
    )
}

/// Why a plug-in file whose effects crashed the runner `times` starts in a
/// row is not loaded (`why`: how the runner ended this time), and when it
/// is tried again.
fn crash_message(path: &Path, why: Option<&str>, times: u32) -> String {
    let why = why.map_or_else(String::new, |w| format!(" ({w})"));
    if times >= CRASHES_BEFORE_GIVING_UP {
        format!(
            "{}: {GAVE_UP} {times} times its effects were read{why}; tried again when the file or BAE changes",
            path.display()
        )
    } else {
        format!(
            "{}: {CRASHED}{why}; tried again when BAE next starts ({times} of {CRASHES_BEFORE_GIVING_UP})",
            path.display()
        )
    }
}

/// Size and modification time (ns) of a plug-in file or bundle.
pub(crate) fn stamp(path: &Path) -> (u64, u64) {
    let meta = std::fs::metadata(path).ok();
    let modified = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64);
    (meta.map_or(0, |m| m.len()), modified)
}

/// AE's localised category key (`$$$/…/Category/Distort=Distort`) as its
/// English name.
pub fn category(raw: &str) -> &str {
    match (raw.starts_with("$$$/"), raw.split_once('=')) {
        (true, Some((_, name))) => name,
        _ => raw,
    }
}

/// What [`register_installed`] did.
#[derive(Debug, Default)]
pub struct Registered {
    /// Effects registered.
    pub effects: usize,
    /// Effects found but not registered, and why.
    pub problems: Vec<String>,
    /// Effects that come with AE (in its application folder) that BAE does
    /// not have, registered from the installed plug-in.
    pub from_ae: Vec<String>,
}

/// The description cache for one scan. The app can save a partial scan
/// without keeping the descriptions alive after registration finishes.
pub struct CacheFile {
    path: PathBuf,
    active: OnceLock<Weak<Scan>>,
}

impl CacheFile {
    /// Use the catalog at this path for one registration pass.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            active: OnceLock::new(),
        }
    }

    fn save(&self) {
        let Some(scan) = self.active.get().and_then(Weak::upgrade) else {
            return;
        };
        // Describing a file releases this lock. Never join a runner at exit.
        let mut cache = scan.cache.lock();
        for (path, names) in scan.general.names() {
            let file = cache.general.get_mut(path);
            if let Some(file) = file.filter(|f| f.names.is_none()) {
                file.names = Some(names.to_vec());
                cache.changed = true;
            }
        }
        if !cache.changed {
            return;
        }
        let result = serde_json::to_vec(&*cache)
            .map_err(std::io::Error::other)
            .and_then(|bytes| bae_platform::settings::write_atomic(&self.path, &bytes));
        match result {
            Ok(()) => cache.changed = false,
            Err(error) => tracing::warn!("Could not save AE plug-in descriptions: {error}"),
        }
    }
}

/// Owned by the app, independently of its detached scanner.
pub(crate) struct SaveOnExit(pub Arc<CacheFile>);

impl Drop for SaveOnExit {
    fn drop(&mut self) {
        self.0.save();
    }
}

/// What the searches found.
#[derive(Clone, Default)]
pub struct Known {
    /// The effects registered: which file each is from, and the file as it was then.
    effects: Arc<Mutex<BTreeMap<String, Source>>>,
    /// What was found and is not used, by the last search.
    unused: Arc<Mutex<Vec<Unused>>>,
}

/// A file, which of its effects, and its size and time.
type Source = (PathBuf, u32, (u64, u64));

impl Known {
    fn source(of: &Installed) -> Source {
        (of.path.clone(), of.effect, stamp(&of.path))
    }

    /// What the last search found and BAE does not use, as far as it is.
    pub fn unused(&self) -> Vec<Unused> {
        self.unused.lock().clone()
    }

    /// Takes the effects that are not in `found` any more out of the registries; how many.
    fn drop_missing(&self, registries: &AppEffectRegistries, found: &[Installed]) -> usize {
        let names: std::collections::HashSet<&str> = (found.iter())
            .map(|f| f.descriptor.match_name.as_str())
            .collect();
        let mut known = self.effects.lock();
        let before = known.len();
        known.retain(|name, _| {
            // (BAE's own effect is behind these.)
            if names.contains(name.as_str()) || PLUGIN_FIRST.contains(&name.as_str()) {
                return true;
            }
            let id = registry_id(name);
            registries.definitions.unregister(&id);
            registries.effects.unregister(&id);
            false
        });
        before - known.len()
    }

    /// Whether that very effect is registered.
    fn has(&self, found: &Installed) -> bool {
        let known = self.effects.lock();
        known.get(found.descriptor.match_name.as_str()) == Some(&Self::source(found))
    }
}

/// What [`search_again`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Effects that are new, or from another file or version now.
    pub found: usize,
    /// Effects whose plug-in is not there any more.
    pub gone: usize,
}

/// [`register_installed`] once more: what is in `known` as it is now stays untouched, what is
/// gone goes, and what did not start is tried again.
pub(crate) fn search_again(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &CacheFile,
    folders: &[PathBuf],
    known: &Known,
) -> Changes {
    // (Whoever writes a project waits for what is being read now.)
    let (pending, registering) = bae_app::PendingRegistrations::start();
    pending.publish();
    let describe = describer(runner_exe, false);
    let (done, gone) = register_known(
        registries,
        notices,
        runner_exe,
        cache_file,
        scan(folders),
        registering,
        describe,
        known,
        true,
    );
    Changes {
        found: done.effects,
        gone,
    }
}

/// Finds the effects in `folders`, describes those not in the cache at
/// `cache_file` (or described by another build of `runner_exe`) with
/// `runner_exe`, and registers them. Publish the PiPL index before starting
/// any runner so project readers can load individual files. Off the UI thread.
///
/// At most [`AT_ONCE`] files are described at a time. In the `background`
/// (the app: nobody waits for the menus to be complete) with little
/// priority, and none is begun while the user plays or drags, except what the
/// open project uses ([`bae_app::PendingRegistrations::first`]).
pub fn register_installed(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &CacheFile,
    folders: &[PathBuf],
    registering: bae_app::Registering,
    background: bool,
) -> Registered {
    let known = Known::default();
    register_first(
        registries,
        notices,
        runner_exe,
        cache_file,
        folders,
        registering,
        background,
        &known,
    )
}

/// [`register_installed`], for a search that comes after it ([`search_again`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn register_first(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &CacheFile,
    folders: &[PathBuf],
    registering: bae_app::Registering,
    background: bool,
    known: &Known,
) -> Registered {
    let describe = describer(runner_exe, background);
    register_known(
        registries,
        notices,
        runner_exe,
        cache_file,
        scan(folders),
        registering,
        describe,
        known,
        false,
    )
    .0
}

/// Reads files' effects with `runner_exe`; with little priority in the `background`, where
/// nobody waits for them.
fn describer(runner_exe: &Path, background: bool) -> Describe {
    let runner = runner_exe.to_owned();
    Box::new(move |path, wanted| {
        let start = std::time::Instant::now();
        let read = || {
            let mut r = Runner::start_for(&runner, path)?;
            if background && !wanted {
                r.stay_in_background(bae_platform::process::lower_priority);
            }
            r.describe(path)
        };
        let result = loop {
            match read() {
                // (Now where the user sees it.)
                Err(RunnerError::Unseen) => {}
                result => break result,
            }
        };
        tracing::debug!(file = ?path.file_name(), elapsed = ?start.elapsed(), "AE plug-in describe");
        result
    })
}

/// What a runner says a plug-in file's effects set up.
type Described = Result<Vec<Result<EffectInfo, String>>, RunnerError>;

/// Reads a plug-in file's effects (in a runner), for somebody who waits for it
/// or not.
type Describe = Box<dyn Fn(&Path, bool) -> Described + Send + Sync>;

/// Plug-in files described at a time.
const AT_ONCE: usize = 2;
/// More while that many of them wait for the user.
const WAIT_AT_ONCE: usize = 4;

/// [`register_installed`], reading files with `describe`, and `again` those that failed
/// before; and how many effects are gone.
#[allow(clippy::too_many_arguments)]
fn register_known(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &CacheFile,
    found: Found,
    registering: bae_app::Registering,
    describe: Describe,
    known: &Known,
    again: bool,
) -> (Registered, usize) {
    let Found {
        effects: mut found,
        others,
        skipped,
        unread,
        general,
    } = found;
    let mut done = Registered {
        problems: skipped.iter().map(ToString::to_string).collect(),
        ..Registered::default()
    };
    let unused = skipped.into_iter().map(|s| Unused {
        path: s.path,
        why: s.why,
    });
    *known.unused.lock() = unused.collect();
    let runner = stamp(runner_exe);
    let mut cache = match std::fs::read(&cache_file.path)
        .ok()
        .and_then(|b| bae_model::read_json::<Cache>(&b).ok())
    {
        Some(c) if c.runner == runner && c.format == DESCRIPTION_FORMAT => c,
        // Another BAE build: only what the last one could not read.
        Some(mut c) if c.format == DESCRIPTION_FORMAT => {
            c.files
                .retain(|_, file| file.effects.iter().all(|e| e.is_ok()));
            Cache {
                changed: true,
                format: DESCRIPTION_FORMAT,
                runner,
                ..c
            }
        }
        found => {
            let (crashes, blocked) = found.map(|c| (c.crashes, c.blocked)).unwrap_or_default();
            Cache {
                changed: false,
                format: DESCRIPTION_FORMAT,
                runner,
                files: BTreeMap::new(),
                crashes,
                blocked,
                general: BTreeMap::new(),
            }
        }
    };
    let fewer_or_more = general.len() != cache.general.len();
    let as_known = |path: PathBuf| {
        let stamp = stamp(&path);
        let known = cache.general.get(&path).filter(|f| f.stamp == stamp);
        let names = known.and_then(|f| f.names.clone());
        (known.is_some(), path, GeneralFile { stamp, names })
    };
    let general: Vec<_> = general.into_iter().map(as_known).collect();
    if fewer_or_more || general.iter().any(|(same, ..)| !same) {
        let lacks =
            |e: &Result<EffectInfo, String>| e.as_ref().is_err_and(|e| e.contains(NOT_PROVIDED));
        cache
            .files
            .retain(|_, file| !file.effects.iter().any(lacks));
        cache.changed = true;
    }
    let files = general
        .iter()
        .map(|(_, path, f)| (path.clone(), f.names.clone()));
    let effects = installed_effects(registries, &found);
    let plugins = Arc::new(General::new(files.collect(), effects));
    plugins.install();
    cache.general = general.into_iter().map(|(_, path, f)| (path, f)).collect();
    for (path, in_ae) in unread {
        match says_itself(&path, in_ae, &mut cache, &describe, again) {
            Ok(effects) => found.extend(effects),
            Err((why, new)) => {
                done.problems.push(why.clone());
                let unused = Unused { path, why };
                if new {
                    notices.post(unused.notice());
                }
                known.unused.lock().push(unused);
            }
        }
    }
    let gone = known.drop_missing(registries, &found);
    found.retain(|f| !known.has(f));
    let mut files: BTreeMap<PathBuf, Vec<Installed>> = BTreeMap::new();
    for f in found {
        files.entry(f.path.clone()).or_default().push(f);
    }
    // Publish all names together, but let cached effects reach the menus
    // before any unrelated runner can block or crash. Keep file order
    // within each group. A project reader may still claim any job.
    let mut files: Vec<_> = files.into_iter().collect();
    // (Those that failed last time come last of all.)
    let unread = |(path, effects): &(PathBuf, Vec<Installed>)| match cache.files.get(path) {
        Some(file) if file.stamp != stamp(path) => 1,
        Some(file) if !file.stands(effects, again) => 2,
        Some(_) => 0,
        None => 1,
    };
    files.sort_by_cached_key(unread);
    let read = files.partition_point(|file| unread(file) == 0);
    let learned = Arc::new(crate::learned::Learned::load(
        cache_file.path.with_file_name("aex-learned.json"),
    ));
    let scan = Arc::new(Scan {
        registries: registries.clone(),
        notices: notices.clone(),
        runner: runner_exe.to_owned(),
        describe,
        cache: Mutex::new(cache),
        learned,
        general: plugins,
        done: Mutex::new(done),
        known: known.clone(),
        others: Mutex::new(others),
        again,
    });
    cache_file
        .active
        .set(Arc::downgrade(&scan))
        .expect("one scan per cache file");
    // Known ones that are not in the menus yet.
    let left = Arc::new(AtomicUsize::new(read));
    let entries = files.into_iter().enumerate().map(|(at, (path, effects))| {
        let names = effects
            .iter()
            .map(|e| e.descriptor.match_name.as_str().to_owned())
            .collect();
        let (scan, left) = (scan.clone(), left.clone());
        (names, move |wanted| {
            let _ = scan.register_file(path, effects, wanted);
            if at < read {
                left.fetch_sub(1, Ordering::Release);
            }
        })
    });
    // One that waits for the user in a window of its own holds up no other.
    let workers = || AT_ONCE + bae_aex_host::windows::waiting().len();
    registering.run_paced(entries, AT_ONCE + WAIT_AT_ONCE, workers, |at| {
        at >= read && (left.load(Ordering::Acquire) > 0 || bae_gpu::warm_up::user_is_busy())
    });
    cache_file.save();
    (std::mem::take(&mut *scan.done.lock()), gone)
}

/// Lists the effects there are for a plug-in that asks for all: BAE's own and those of the
/// plug-ins found, which AE has all before it starts any.
fn installed_effects(
    registries: &AppEffectRegistries,
    found: &[Installed],
) -> Box<bae_aex_host::general::Effects> {
    let registries = registries.clone();
    let of_files: Vec<InstalledEffect> = found
        .iter()
        .map(|f| InstalledEffect {
            match_name: f.descriptor.match_name.as_str().to_owned(),
            name: f.descriptor.name.clone(),
            category: category(&f.descriptor.category).to_owned(),
        })
        .collect();
    Box::new(move || {
        let own = registries.definitions.snapshot();
        let own = own.iter().map(|entry| InstalledEffect {
            match_name: entry.item().match_name.clone(),
            name: entry.item().name.clone(),
            category: entry.item().category.clone(),
        });
        let mut all: BTreeMap<String, InstalledEffect> = of_files
            .iter()
            .cloned()
            .map(|e| (e.match_name.clone(), e))
            .collect();
        all.extend(own.map(|e| (e.match_name.clone(), e)));
        all.into_values().collect()
    })
}

/// The effects of a file without a PiPL that can be read: it is asked, in a
/// runner, unless the cache has what it said. (Few plug-ins are like this; AE
/// takes them.) Else why there are none, and whether that is new.
fn says_itself(
    path: &Path,
    in_ae: bool,
    cache: &mut Cache,
    describe: &Describe,
    again: bool,
) -> Result<Vec<Installed>, (String, bool)> {
    let stamp = stamp(path);
    let known = cache.files.get(path).filter(|f| f.stamp == stamp);
    // (Of several one that fails takes none of the others with it.)
    let failed = |effects: &[Result<EffectInfo, String>]| {
        let all = effects.iter().all(Result::is_err);
        effects.first()?.as_ref().err().filter(|_| all).cloned()
    };
    let before = known.and_then(|file| failed(&file.effects));
    // (Everything else waits for this: one that was loaded and failed is asked again only when
    // the user has BAE search.)
    let anew = before
        .as_ref()
        .is_some_and(|why| again || NotLoaded::of(why).is_some_and(|cause| cause.is_the_systems()));
    let effects = match known {
        Some(file) if !anew => file.effects.clone(),
        _ => {
            let effects =
                describe(path, false).unwrap_or_else(|e| vec![Err(of_file(path, e.to_string()))]);
            cache.changed = true;
            let file = CachedFile {
                stamp,
                effects: effects.clone(),
            };
            cache.files.insert(path.to_owned(), file);
            effects
        }
    };
    if let Some(why) = failed(&effects) {
        let new = before.as_ref() != Some(&why);
        return Err((why, new));
    }
    let effect = |(i, info): (usize, Result<EffectInfo, String>)| {
        let named = info.and_then(|info| {
            let name = MatchName::new(&info.match_name).map_err(|e| e.to_string())?;
            Ok((name, info))
        });
        let not = |why| tracing::info!("one of {}'s effects is not there: {why}", path.display());
        let (match_name, info) = named.map_err(not).ok()?;
        Some(Installed {
            path: path.to_owned(),
            effect: i as u32,
            descriptor: PluginDescriptor {
                name: info.name,
                category: info.category,
                ..PluginDescriptor::registered(match_name)
            },
            in_ae,
        })
    };
    Ok(effects.into_iter().enumerate().filter_map(effect).collect())
}

/// `why` with the file's path before it, unless it has that.
fn of_file(path: &Path, why: String) -> String {
    let path = path.display().to_string();
    match why.starts_with(&path) {
        true => why,
        false => format!("{path}: {why}"),
    }
}

struct Scan {
    registries: AppEffectRegistries,
    notices: Notices,
    runner: PathBuf,
    describe: Describe,
    cache: Mutex<Cache>,
    learned: Arc<crate::learned::Learned>,
    general: Arc<General>,
    done: Mutex<Registered>,
    known: Known,
    /// The same effects in other files ([`Found::others`]), as far as they were not tried.
    others: Mutex<Vec<Installed>>,
    /// What failed before is tried again, whatever it was.
    again: bool,
}

impl Scan {
    /// Registers `effects`, which the file at `path` has; whether they are all there then.
    fn register_file(&self, path: PathBuf, effects: Vec<Installed>, wanted: bool) -> bool {
        let stamp = stamp(&path);
        let blocked = blocked_quarantine(&path);
        let mut cache = self.cache.lock();
        // Crashes of this file as it is, by this runner.
        let crashed = cache
            .crashes
            .get(&path)
            .filter(|c| c.stamp == stamp && c.runner == cache.runner)
            .map_or(0, |c| c.times);
        // Why the file is not loaded, for a notice.
        let mut not_loaded = None;
        // The same as last time is not said again.
        let before = cache.files.get(&path).filter(|c| c.stamp == stamp);
        let before = before.and_then(|c| c.failed(&effects)).map(str::to_owned);
        let described = match cache.files.get(&path) {
            // A failure from before macOS's block was known is tried again.
            Some(c)
                if c.stamp == stamp
                    && c.stands(&effects, self.again)
                    && !(blocked.is_some() && before.is_some()) =>
            {
                c.effects.clone()
            }
            _ if blocked.is_none() && crashed >= CRASHES_BEFORE_GIVING_UP && !self.again => {
                let message = crash_message(&path, None, crashed);
                not_loaded = Some(message.clone());
                vec![Err(message)]
            }
            _ if blocked.is_some()
                && cache.blocked.get(&path) == blocked.as_ref()
                && !self.again =>
            {
                vec![Err(blocked_message(&path))]
            }
            _ => {
                // A project reader must be able to describe a different file
                // while this runner is loading its plug-in.
                let described = MutexGuard::unlocked(&mut cache, || {
                    let first = (self.describe)(&path, wanted);
                    // A crash that does not happen again is passed over (a
                    // quarantined file would only hang again, and so would
                    // a plug-in that did not answer: it is tried next start).
                    match (&first, &blocked) {
                        (Err(e @ RunnerError::Crashed(why)), None) if !e.timed_out() => {
                            tracing::warn!(
                                "AE plug-in {}: the runner crashed reading its effects ({why}); reading them once more",
                                path.display()
                            );
                            (self.describe)(&path, wanted)
                        }
                        (Err(RunnerError::CudaCrashed), _) => (self.describe)(&path, wanted),
                        _ => first,
                    }
                });
                cache.changed = true;
                // A quarantined file the user has not allowed hangs in
                // macOS's check when it is loaded.
                if let (Err(RunnerError::Crashed(_)), Some(value)) = (&described, &blocked) {
                    cache.blocked.insert(path.clone(), value.clone());
                    vec![Err(blocked_message(&path))]
                } else if let Err(RunnerError::Crashed(why)) = &described {
                    // Not kept with the files: tried again next start.
                    cache.files.remove(&path);
                    cache.blocked.remove(&path);
                    let times = crashed + 1;
                    let runner = cache.runner;
                    cache.crashes.insert(
                        path.clone(),
                        Crashes {
                            stamp,
                            runner,
                            times,
                        },
                    );
                    let message = crash_message(&path, Some(why), times);
                    not_loaded = Some(message.clone());
                    vec![Err(message)]
                } else {
                    cache.blocked.remove(&path);
                    cache.crashes.remove(&path);
                    let read = described
                        .unwrap_or_else(|e| vec![Err(e.to_string())])
                        .into_iter()
                        .map(|r| r.map_err(|e| of_file(&path, e)));
                    let file = CachedFile {
                        stamp,
                        effects: read.collect(),
                    };
                    // Said when it is new, not at every start. (Of a file with several, that
                    // one of them lacks something of BAE's; Adobe's own BAE does not need.)
                    let lacks = |e: &&String| e.contains(NOT_PROVIDED);
                    let mut errors = file.effects.iter().filter_map(|e| e.as_ref().err());
                    let whole = file.failed(&effects).filter(|_| !is_adobes(&path));
                    not_loaded = (errors.find(lacks).map(String::as_str).or(whole))
                        .filter(|why| before.as_deref() != Some(why))
                        .map(str::to_owned);
                    let read = file.effects.clone();
                    cache.files.insert(path.clone(), file);
                    read
                }
            }
        };
        if blocked.is_some() && cache.blocked.contains_key(&path) {
            not_loaded = Some(blocked_message(&path));
        }
        drop(cache);
        // Why one of them is not there, nor from elsewhere.
        let mut failed = None;
        for installed in effects {
            // A file that could not be described has one error for all.
            let entry = described
                .get(installed.effect as usize)
                .or(described.first().filter(|r| r.is_err()));
            let info = match entry {
                Some(Ok(info)) => info,
                Some(Err(e)) => {
                    self.done.lock().problems.push(e.clone());
                    if !self.is_elsewhere(&installed, wanted) {
                        failed.get_or_insert_with(|| e.clone());
                    }
                    continue;
                }
                None => continue,
            };
            let name = installed.descriptor.match_name.as_str();
            match register(
                &self.registries,
                &self.notices,
                &self.runner,
                &installed,
                info,
                &self.learned,
            ) {
                Ok(true) => {
                    tracing::debug!("AE plug-in effect {name} registered");
                    let source = Known::source(&installed);
                    self.known.effects.lock().insert(name.to_owned(), source);
                    let mut done = self.done.lock();
                    done.effects += 1;
                    if installed.in_ae {
                        done.from_ae.push(name.to_owned());
                    }
                }
                Ok(false) => tracing::debug!("AE plug-in effect {name}: BAE has its own"),
                // Described, so it runs: BAE failing to take it is BAE's
                // problem, said where it is seen.
                Err(e) => {
                    tracing::warn!("AE plug-in effect not registered: {e}");
                    self.done.lock().problems.push(e.clone());
                    failed.get_or_insert(e);
                }
            }
        }
        let Some(why) = failed else {
            return true;
        };
        let unused = Unused { path, why };
        if let Some(detail) = not_loaded {
            self.notices.post(Notice {
                detail,
                ..unused.notice()
            });
        }
        self.known.unused.lock().push(unused);
        false
    }

    /// Whether `effect`, whose file did not start, is there all the same: BAE has its own, or
    /// another file has it and starts.
    fn is_elsewhere(&self, effect: &Installed, wanted: bool) -> bool {
        let name = &effect.descriptor.match_name;
        let own = self.registries.definitions.get(&registry_id(name.as_str()));
        if own.is_some_and(|own| !is_plugins(&own)) {
            return true;
        }
        let other = {
            let mut others = self.others.lock();
            let at = others.iter().position(|o| o.descriptor.match_name == *name);
            at.map(|at| others.remove(at))
        };
        other.is_some_and(|other| {
            self.known.has(&other) || self.register_file(other.path.clone(), vec![other], wanted)
        })
    }
}

/// Whether an effect is an AE plug-in's, not BAE's own.
fn is_plugins(effect: &bae_model::EffectDef) -> bool {
    effect.plugin.as_ref().is_some_and(|p| p.id == OWNER)
}

/// Effects BAE has of its own whose plug-in is used all the same where AE is installed.
/// Of AE's own none is left that the plug-in draws (`docs/effects/ae-accuracy.md` has the
/// numbers and the times): CC Particle World's is there for its controls, which have the
/// Opacity Map to draw, and BAE draws it ([`Effect::stand_in`]).
const PLUGIN_FIRST: &[&str] = &["CC Particle World"];

/// Plug-ins' effects BAE draws itself where the plug-in is installed: alike to the eye, and
/// much faster than a plug-in can be made (docs/spec/aex-compat.md §3.17 says when one may be
/// here). The project keeps the plug-in's effect, with its parameters and its own data.
pub const REPLACEMENTS: &[Replacement] = &[
    Replacement {
        name: "Deep Glow",
        is: is_deep_glow,
        by: bae_render::effect::DEEP_GLOW_ID,
        setting: "previews.deep_glow_by_bae",
    },
    Replacement {
        name: "LaForge Crates Long Shadow",
        is: |effect| effect.match_name == "PC_CratesLongShadow",
        by: bae_render::effect::LONG_SHADOW_ID,
        setting: "previews.laforge_by_bae",
    },
];

/// One of [`REPLACEMENTS`].
pub struct Replacement {
    /// The plug-in, for people.
    pub name: &'static str,
    /// Whether an effect is it, in any version.
    is: fn(&bae_model::EffectDef) -> bool,
    /// What draws it, in the registry of effects. It says itself which of its controls is
    /// which of the plug-in's ([`bae_render::Effect::stand_in`]) and what it does not draw,
    /// which the plug-in does then ([`bae_render::Effect::resolve_alias_by_keys`]).
    by: &'static str,
    /// The setting that leaves it to the plug-in when it is off; one for a maker's effects.
    pub setting: &'static str,
}

/// Plugin Everything's Deep Glow 2 and Deep Glow.
fn is_deep_glow(effect: &bae_model::EffectDef) -> bool {
    // (The first one's match name is not known here for sure; its name is.)
    effect.match_name == "PEDG2"
        || (effect.category == "Plugin Everything" && effect.name.starts_with("Deep Glow"))
}

fn replacement(effect: &bae_model::EffectDef) -> Option<&'static Replacement> {
    REPLACEMENTS.iter().find(|r| (r.is)(effect))
}

/// The settings of [`REPLACEMENTS`] that are off.
pub(crate) type Off = Vec<&'static str>;
static OFF: Mutex<Off> = Mutex::new(Vec::new());

/// Whether BAE draws what `replacement` is for, or the plug-in does (its setting). Also
/// while they are being used.
pub fn draw(replacement: &Replacement, on: bool) {
    let mut off = OFF.lock();
    if off.contains(&replacement.setting) != on {
        return;
    }
    match on {
        true => off.retain(|setting| *setting != replacement.setting),
        false => off.push(replacement.setting),
    }
    for effect in crate::effect::dialog::all() {
        if self::replacement(&effect.def).is_some_and(|r| r.setting == replacement.setting)
            && let Some(registries) = &effect.registries
        {
            effect.again(drawn_by_bae(registries, &effect.def, &off));
        }
    }
}

/// An effect of the project uses what only its plug-in has: it is called where `effect`
/// is, and has to be waited for ([`Ours::plugin_too`]).
pub(crate) fn plugin_draws_too(effect: &AexEffect, ours: &Ours) {
    // (Not when Preferences just changed that, nor once more for each frame of an export,
    // which goes on with the effects it began with.)
    let off = OFF.lock();
    let now = crate::effect::dialog::find(&effect.def.match_name);
    let known = now.is_some_and(|e| e.ours.as_ref().is_some_and(|ours| ours.plugin_too));
    let left = replacement(&effect.def).is_some_and(|r| off.contains(&r.setting));
    if !left && !known {
        effect.again(Some(Ours {
            plugin_too: true,
            ..ours.clone()
        }));
    }
}

/// What BAE draws in the place of `effect`, if it does.
pub(crate) fn drawn_by_bae(
    registries: &AppEffectRegistries,
    effect: &bae_model::EffectDef,
    off: &Off,
) -> Option<Ours> {
    let replacement = replacement(effect).filter(|r| !off.contains(&r.setting))?;
    let ours = registries.effects.get(replacement.by)?;
    Some(Ours {
        effect: ours.stand_in(effect)?,
        plugin_too: false,
    })
}

/// Registers one effect; `false` when BAE has its own.
fn register(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    installed: &Installed,
    info: &EffectInfo,
    learned: &Arc<crate::learned::Learned>,
) -> Result<bool, String> {
    let name = installed.descriptor.match_name.as_str();
    let mut def = effect_def(&installed.descriptor, &info.caps, &info.params)
        .map_err(|e| format!("{name}: {e}"))?
        .def;
    def.category = category(&def.category).to_owned();
    let id = registry_id(name).into_owned();
    let own = PLUGIN_FIRST
        .contains(&name)
        .then(|| crate::effect::Own::of(registries, &id))
        .flatten();
    if own.is_none()
        && registries
            .definitions
            .get(&id)
            .is_some_and(|d| !is_plugins(&d))
    {
        return Ok(false);
    }
    let plugin = Arc::new(Plugin::new(
        installed.path.clone(),
        installed.effect,
        def.name.clone(),
        runner_exe.to_owned(),
        notices.clone(),
        name.to_owned(),
        learned.clone(),
    ));
    let in_its_place = own.as_ref().and_then(|own| {
        let effect = own.effect.item().stand_in(&def)?;
        Some(Ours {
            effect,
            plugin_too: false,
        })
    });
    let mut effect = AexEffect::new(def.clone(), plugin, info.params.clone(), info.caps);
    effect.options_button = info.options_button.clone();
    effect.own = own;
    effect.registries = Some(registries.clone());
    // (Not changed until it is registered.)
    let off = OFF.lock();
    effect.ours = in_its_place.or_else(|| drawn_by_bae(registries, &def, &off));
    let effect = Arc::new(effect);
    AexEffect::track(&effect);
    let owner = Owner::plugin(OWNER);
    // Project readers take a published definition as ready to render.
    registries
        .effects
        .replace(owner.clone(), id.as_str(), effect)
        .map_err(|e| format!("{name}: {e}"))?;
    registries
        .definitions
        .replace(owner, id.as_str(), Arc::new(def))
        .map_err(|e| format!("{name}: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod dialog_test;

#[cfg(test)]
mod tests {
    use super::*;

    /// A first search, with `describe` instead of a runner.
    fn first_with(
        registries: &AppEffectRegistries,
        notices: &Notices,
        runner_exe: &Path,
        cache_file: &CacheFile,
        found: Found,
        registering: bae_app::Registering,
        describe: Describe,
    ) -> Registered {
        let known = Known::default();
        register_known(
            registries,
            notices,
            runner_exe,
            cache_file,
            found,
            registering,
            describe,
            &known,
            false,
        )
        .0
    }

    /// Searching again registers what is new or changed, takes away what is gone, and leaves
    /// the rest alone: the open project goes on with it.
    #[test]
    fn searching_again_touches_only_what_changed() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let file = |name: &str, version: u32| {
            let path = root.join(format!("{name}.plugin"));
            let _ = std::fs::remove_dir_all(&path);
            bae_aex_host::testing::effect_bundle(&path, name, name, version);
            let file = bae_aex_host::binary::read_plugin(&path).unwrap();
            Installed {
                path,
                effect: 0,
                descriptor: file.effects[0].clone(),
                in_ae: false,
            }
        };
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let registries = AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let (known, asked) = (Known::default(), Arc::new(AtomicUsize::new(0)));
        let search = |found: &[Installed]| {
            let asked = asked.clone();
            let describe = move |path: &Path, _: bool| {
                asked.fetch_add(1, Ordering::Relaxed);
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                Ok(vec![Ok(EffectInfo {
                    match_name: name.clone(),
                    name,
                    category: "Test".into(),
                    caps: bae_aex_host::caps::EffectCaps::default(),
                    params: Vec::new(),
                    options_button: None,
                    idle: false,
                })])
            };
            let (done, gone) = register_known(
                &registries,
                &Notices::default(),
                &runner,
                &CacheFile::new(root.join("cache.json")),
                found.to_vec().into(),
                bae_app::PendingRegistrations::start().1,
                Box::new(describe),
                &known,
                true,
            );
            assert_eq!(done.problems, Vec::<String>::new());
            (done.effects, gone)
        };
        let effect = |name: &str| registries.effects.get(&registry_id(name));
        let (stays, goes) = (file("Stays", 1), file("Goes", 1));
        assert_eq!(search(&[stays.clone(), goes.clone()]), (2, 0));
        let before = effect("Stays").unwrap();
        assert_eq!(search(&[stays.clone(), goes]), (0, 0));
        assert_eq!(search(&[stays.clone(), file("New", 1)]), (1, 1));
        assert!(effect("Goes").is_none() && effect("New").is_some());
        assert!(Arc::ptr_eq(&before, &effect("Stays").unwrap()));
        assert_eq!(asked.load(Ordering::Relaxed), 3);
        // Another version in the same place.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let stays = file("Stays", 2);
        assert_eq!(search(std::slice::from_ref(&stays)), (1, 1));
        assert!(!Arc::ptr_eq(&before, &effect("Stays").unwrap()));
    }

    /// An unrelated file is still loading when the user exits. The effect
    /// requested by the project should already be available next start,
    /// even if that earlier file blocks again.
    #[test]
    fn early_exit_saves_project_effects_and_cache_hits_register_first() {
        use bae_aex_host::caps::EffectCaps;
        use std::sync::mpsc;
        use std::time::Duration;

        let root = std::env::temp_dir().join(format!("bae-aex-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let runner = root.join("runner");
        let path = root.join("cache.json");
        let mut found = Vec::new();
        for name in ["Blocked", "Needed"] {
            // Use synthetic PiPLs directly, independent of the host OS.
            let path = root.join(format!("{name}.plugin"));
            bae_aex_host::testing::effect_bundle(&path, name, name, 1);
            let file = bae_aex_host::binary::read_plugin(&path).unwrap();
            found.push(Installed {
                path,
                effect: 0,
                descriptor: file.effects[0].clone(),
                in_ae: false,
            });
        }
        std::fs::write(&runner, "1").unwrap();
        let registries = || AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let first = registries();
        let (pending, registering) = bae_app::PendingRegistrations::start();
        let cache = Arc::new(CacheFile::new(path.clone()));
        let on_exit = SaveOnExit(cache.clone());
        let (started, blocked) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        std::thread::scope(|scope| {
            let files = found.clone();
            scope.spawn(|| {
                first_with(
                    &first,
                    &Notices::default(),
                    &runner,
                    &cache,
                    files.into(),
                    registering,
                    Box::new(move |file, _| {
                        if file.ends_with("Blocked.plugin") {
                            started.send(()).unwrap();
                            wait.lock().recv_timeout(Duration::from_secs(5)).unwrap();
                            return Ok(Vec::new());
                        }
                        Ok(vec![Ok(EffectInfo {
                            name: "Needed".into(),
                            category: "Test".into(),
                            match_name: "Needed".into(),
                            caps: EffectCaps::default(),
                            params: Vec::new(),
                            options_button: None,
                            idle: false,
                        })])
                    }),
                );
            });
            blocked.recv_timeout(Duration::from_secs(5)).unwrap();
            pending.resolve("Needed");
            drop(on_exit);
            let second = registries();
            let definitions = second.definitions.clone();
            let done = first_with(
                &second,
                &Notices::default(),
                &runner,
                &CacheFile::new(path),
                found.into(),
                bae_app::PendingRegistrations::start().1,
                Box::new(move |file, _| {
                    assert!(file.ends_with("Blocked.plugin"));
                    assert!(definitions.get(&registry_id("Needed")).is_some());
                    Ok(Vec::new())
                }),
            );
            assert_eq!(done.effects, 1);
            resume.send(()).unwrap();
        });
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A plug-in that hangs when its effects are read (its runner is
    /// stopped as not answering) is read once, not again right away; it
    /// is said not to be loaded, and the scan goes on to the next file.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_plugin_that_hangs_is_not_read_again_and_the_scan_goes_on() {
        use bae_aex_host::caps::EffectCaps;
        let root = std::env::temp_dir().join(format!("bae-aex-hang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Plug-ins");
        bae_aex_host::testing::effect_bundle(
            &folder.join("Stuck.plugin"),
            "Vendor Stuck",
            "Stuck",
            1,
        );
        bae_aex_host::testing::effect_bundle(&folder.join("Fine.plugin"), "Vendor Fine", "Fine", 1);
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let stuck_reads = Arc::new(AtomicUsize::new(0));
        let counted = stuck_reads.clone();
        let describe: Describe = Box::new(move |path, _| {
            if path.ends_with("Stuck.plugin") {
                counted.fetch_add(1, Ordering::SeqCst);
                return Err(RunnerError::Crashed(
                    "the plug-in did not answer within 30 s and was stopped".into(),
                ));
            }
            Ok(vec![Ok(EffectInfo {
                name: "Fine".into(),
                category: "Test".into(),
                match_name: "Vendor Fine".into(),
                caps: EffectCaps::default(),
                params: Vec::new(),
                options_button: None,
                idle: false,
            })])
        });
        let notices = Notices::default();
        let registries = AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let done = first_with(
            &registries,
            &notices,
            &runner,
            &CacheFile::new(root.join("cache/aex-plugins.json")),
            scan(std::slice::from_ref(&folder)),
            bae_app::PendingRegistrations::start().1,
            describe,
        );
        assert_eq!(stuck_reads.load(Ordering::SeqCst), 1);
        assert_eq!(done.effects, 1, "{:?}", done.problems);
        assert!(
            done.problems
                .iter()
                .any(|p| p.contains("did not answer") && p.ends_with("(1 of 3)")),
            "{:?}",
            done.problems
        );
        let posted = notices.take();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].plugin, "Stuck.plugin");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Cineware in the plug-in folder: no runner is started for it and nothing
    /// is said, not even of what an earlier BAE noted about it.
    #[cfg(target_os = "macos")]
    #[test]
    fn cineware_is_not_read_and_not_mentioned() {
        let root = std::env::temp_dir().join(format!("bae-aex-cineware-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Plug-ins");
        let cineware = folder.join("Cineware by Maxon/Cineware_AE_Effect.plugin");
        bae_aex_host::testing::effect_bundle(&cineware, "CINEMA 4D Effect", "Cineware", 1);
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let cache = root.join("cache.json");
        let noted = Cache {
            changed: false,
            format: DESCRIPTION_FORMAT,
            runner: stamp(&runner),
            files: BTreeMap::new(),
            crashes: BTreeMap::from([(
                cineware.clone(),
                Crashes {
                    stamp: stamp(&cineware),
                    runner: stamp(&runner),
                    times: CRASHES_BEFORE_GIVING_UP,
                },
            )]),
            blocked: BTreeMap::new(),
            general: BTreeMap::new(),
        };
        std::fs::write(&cache, serde_json::to_vec(&noted).unwrap()).unwrap();
        let notices = Notices::default();
        let done = first_with(
            &AppEffectRegistries {
                definitions: Arc::new(bae_app::Registry::default()),
                effects: Arc::new(bae_app::Registry::default()),
            },
            &notices,
            &runner,
            &CacheFile::new(cache),
            scan(std::slice::from_ref(&folder)),
            bae_app::PendingRegistrations::start().1,
            Box::new(|path, _| panic!("{} was read", path.display())),
        );
        assert_eq!((done.effects, notices.take()), (0, Vec::new()));
        assert!(done.problems.is_empty(), "{:?}", done.problems);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A plug-in that did not start for want of a suite: which one is said when
    /// it is read, not again at every start; another build of BAE reads it
    /// again.
    #[test]
    fn what_a_plugin_lacks_is_said_once() {
        let root = std::env::temp_dir().join(format!("bae-aex-lacks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join("Movie.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Movie", "Movie", 1);
        let file = bae_aex_host::binary::read_plugin(&path).unwrap();
        let found = vec![Installed {
            path,
            effect: 0,
            descriptor: file.effects[0].clone(),
            in_ae: true,
        }];
        let runner = root.join("runner");
        let reads = Arc::new(AtomicUsize::new(0));
        std::fs::write(&runner, "1").unwrap();
        let start = || {
            let notices = Notices::default();
            let counted = reads.clone();
            first_with(
                &AppEffectRegistries {
                    definitions: Arc::new(bae_app::Registry::default()),
                    effects: Arc::new(bae_app::Registry::default()),
                },
                &notices,
                &runner,
                &CacheFile::new(root.join("cache.json")),
                found.clone().into(),
                bae_app::PendingRegistrations::start().1,
                Box::new(move |_, _| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    let why = format!("GLOBAL_SETUP failed (13); {NOT_PROVIDED}SP Suites Suite v2");
                    Ok(vec![Err(why)])
                }),
            );
            notices.take()
        };
        let said = start();
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].plugin, "Movie.plugin");
        assert_eq!(
            NotLoaded::of(&said[0].detail),
            Some(NotLoaded::Lacks("SP Suites Suite v2"))
        );
        assert!(start().is_empty());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        std::fs::write(&runner, "another build").unwrap();
        assert_eq!(start().len(), 1);
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// What a plug-in lacked may be there at the next start: one that did not start is tried
    /// again then, and said again only if it is for something else.
    #[test]
    fn what_did_not_start_is_tried_again() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let path = root.join("Glow.plugin");
        bae_aex_host::testing::effect_bundle(&path, "Vendor Glow", "Glow", 1);
        let effects = bae_aex_host::binary::read_plugin(&path).unwrap().effects;
        let found = || -> Found {
            let descriptor = effects[0].clone();
            let (path, effect, in_ae) = (path.clone(), 0, false);
            vec![Installed {
                path,
                effect,
                descriptor,
                in_ae,
            }]
            .into()
        };
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let reads = Arc::new(AtomicUsize::new(0));
        let known = Known::default();
        let start = |answer: Result<(), &str>, again: bool| {
            let answer = answer.map_err(str::to_owned);
            let (notices, counted) = (Notices::default(), reads.clone());
            let (done, _) = register_known(
                &no_registries(),
                &notices,
                &runner,
                &CacheFile::new(root.join("cache.json")),
                found(),
                bae_app::PendingRegistrations::start().1,
                Box::new(move |_, _| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    match &answer {
                        Ok(()) => Ok(vec![Ok(described("Vendor Glow"))]),
                        Err(why) => Err(RunnerError::Failed(why.clone())),
                    }
                }),
                &if again {
                    known.clone()
                } else {
                    Known::default()
                },
                again,
            );
            let said: Vec<_> = notices.take().into_iter().map(|n| n.detail).collect();
            (reads.swap(0, Ordering::SeqCst), done.effects, said.len())
        };
        let lacks = format!("cannot load it (os error 126); {NOT_HERE}MSVCP140.dll");
        assert_eq!(start(Err(&lacks), false), (1, 0, 1));
        assert_eq!(
            start(Err(&lacks), false),
            (1, 0, 0),
            "the same is not said again"
        );
        assert_eq!(start(Err("GLOBAL_SETUP failed (3)"), false), (1, 0, 1));
        assert_eq!(start(Ok(()), false), (1, 1, 0));
        assert_eq!(
            start(Err(&lacks), false),
            (0, 1, 0),
            "what was read is kept"
        );

        // What trying it anew does not help, or the user did not want, waits for the user.
        for text in [
            format!("it failed; {NOT_PROVIDED}A Suite v1"),
            format!("SETUP {CLOSED}"),
        ] {
            std::fs::write(path.join("Contents/again"), &text).unwrap();
            std::fs::remove_file(root.join("cache.json")).unwrap();
            assert_eq!(start(Err(&text), false).0, 1);
            assert_eq!(start(Err(&text), false).0, 0, "{text}");
            assert_eq!(start(Err(&text), true).0, 1, "{text}");
            let unused = known.unused();
            assert_eq!(unused.len(), 1, "{unused:?}");
            assert_eq!(
                (unused[0].path.as_path(), unused[0].name().as_str()),
                (&*path, "Glow.plugin")
            );
            assert_eq!(start(Ok(()), true), (1, 1, 0));
            assert_eq!(known.unused(), []);
            known.effects.lock().clear();
        }
    }

    /// Of an effect that two files have, the second is used where the first does not start.
    #[test]
    fn another_copy_is_used_where_one_does_not_start() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let copies = ["Broken.plugin", "Works.plugin"].map(|name| {
            let path = root.join(name);
            bae_aex_host::testing::effect_bundle(&path, "Vendor Glow", "Glow", 1);
            let file = bae_aex_host::binary::read_plugin(&path).unwrap();
            let descriptor = file.effects[0].clone();
            Installed {
                path,
                effect: 0,
                descriptor,
                in_ae: false,
            }
        });
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let (registries, known, notices) = (no_registries(), Known::default(), Notices::default());
        let search = |mended: bool| {
            let [first, second] = copies.clone();
            let mut found = Found::from(vec![first]);
            found.others.push(second);
            let describe =
                move |path: &Path, _: bool| match path.ends_with("Works.plugin") || mended {
                    true => Ok(vec![Ok(described("Vendor Glow"))]),
                    false => Err(RunnerError::Failed("it is broken".into())),
                };
            register_known(
                &registries,
                &notices,
                &runner,
                &CacheFile::new(root.join("cache.json")),
                found,
                bae_app::PendingRegistrations::start().1,
                Box::new(describe),
                &known,
                true,
            )
            .0
            .effects
        };
        let used = || known.effects.lock()["Vendor Glow"].0.clone();
        assert_eq!((search(false), used()), (1, copies[1].path.clone()));
        assert_eq!((search(false), used()), (0, copies[1].path.clone()));
        assert_eq!((known.unused(), notices.take()), (Vec::new(), Vec::new()));
        assert_eq!((search(true), used()), (1, copies[0].path.clone()));
    }

    fn no_registries() -> AppEffectRegistries {
        AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        }
    }

    fn described(match_name: &str) -> EffectInfo {
        EffectInfo {
            name: match_name.into(),
            category: "Test".into(),
            match_name: match_name.into(),
            caps: bae_aex_host::caps::EffectCaps::default(),
            params: Vec::new(),
            options_button: None,
            idle: false,
        }
    }

    /// What the log says of a plug-in is a cause the user can do something about.
    #[test]
    fn the_cause_is_known_from_what_was_said() {
        use NotLoaded as N;
        let lacks =
            |files: &str| format!("X.aex: LoadLibraryExW failed (os error 126); {NOT_HERE}{files}");
        let (runtime, mixed) = (
            "MSVCP140.dll, VCRUNTIME140_1.dll",
            "beside.dll, MSVCP140.dll",
        );
        for (said, cause) in [
            (lacks(runtime), Some(N::Runtime(runtime))),
            (lacks(mixed), Some(N::Files(mixed))),
            (
                RunnerError::Start("it is gone".into()).to_string(),
                Some(N::Runner),
            ),
            (format!("X.aex: {NO_CODE}: Glow"), Some(N::OtherComputer)),
            ("X.aex: GLOBAL_SETUP failed (512)".into(), Some(N::Closed)),
            (
                "X.aex: GLOBAL_SETUP failed (513): No licence.".into(),
                Some(N::Refused("No licence.")),
            ),
            (
                "X.aex: PARAMS_SETUP failed (-5)".into(),
                Some(N::Refused("-5")),
            ),
            ("something else".into(), None),
        ] {
            assert_eq!(N::of(&said), cause, "{said}");
        }
        if cfg!(windows) {
            let of = |code: u32| format!("X.aex: LoadLibraryExW failed: … (os error {code})");
            for (code, cause) in [
                (5, N::NoAccess),
                (127, N::Outdated),
                (193, N::OtherComputer),
                (4551, N::Forbidden),
            ] {
                assert_eq!(N::of(&of(code)), Some(cause), "{code}");
            }
            assert_eq!(N::of("GetProcAddress failed: … (os error 127)"), None);
        }
    }

    /// A file without a PiPL that can be read says itself which effects it has: it
    /// is asked once, its effects are there under the names it says, and at the
    /// next start too without asking.
    #[test]
    fn a_file_that_says_itself_what_it_is_is_asked_once() {
        use bae_aex_host::caps::EffectCaps;
        let root = std::env::temp_dir().join(format!("bae-aex-says-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Plug-ins");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Told.aex");
        std::fs::write(&file, b"code \0PluginDataEntryFunction2\0 more").unwrap();
        std::fs::write(folder.join("Other.aex"), b"code of something else").unwrap();
        let found = || Found {
            unread: vec![(file.clone(), false)],
            ..Found::default()
        };
        assert_eq!(
            bae_aex_host::binary::registers_itself(&file).as_deref(),
            Some(&*file)
        );
        assert_eq!(
            bae_aex_host::binary::registers_itself(&folder.join("Other.aex")),
            None
        );
        // One for AE 27 may have the newest of the functions only.
        std::fs::write(folder.join("New.aex"), b"\0PluginDataEntryFunction3\0").unwrap();
        assert!(bae_aex_host::binary::registers_itself(&folder.join("New.aex")).is_some());
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let reads = Arc::new(AtomicUsize::new(0));
        let start = || {
            let registries = AppEffectRegistries {
                definitions: Arc::new(bae_app::Registry::default()),
                effects: Arc::new(bae_app::Registry::default()),
            };
            let counted = reads.clone();
            let done = first_with(
                &registries,
                &Notices::default(),
                &runner,
                &CacheFile::new(root.join("cache.json")),
                found(),
                bae_app::PendingRegistrations::start().1,
                Box::new(move |_, _| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    Ok(vec![Ok(EffectInfo {
                        name: "Told".into(),
                        category: "Test".into(),
                        match_name: "Vendor Told".into(),
                        caps: EffectCaps::default(),
                        params: Vec::new(),
                        options_button: None,
                        idle: false,
                    })])
                }),
            );
            assert_eq!(done.effects, 1, "{:?}", done.problems);
            let there = registries.effects.get(&registry_id("Vendor Told"));
            assert!(there.is_some());
        };
        start();
        start();
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// One that says itself what it is and does not start: what the system did not load is
    /// tried again at the next start, what was loaded and failed when the user searches; of
    /// several effects those are there that start.
    #[test]
    fn a_file_that_says_itself_what_it_is_says_why_it_is_not_there() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("Told.aex");
        std::fs::write(&file, b"\0PluginDataEntryFunction2\0").unwrap();
        let runner = root.path().join("runner");
        std::fs::write(&runner, "1").unwrap();
        let known = Known::default();
        let search = |answer: Vec<Result<&str, &str>>, again: bool| {
            let asked = Arc::new(AtomicUsize::new(0));
            let (counted, notices) = (asked.clone(), Notices::default());
            let answer: Vec<_> = answer
                .into_iter()
                .map(|a| a.map(described).map_err(str::to_owned))
                .collect();
            let (done, _) = register_known(
                &no_registries(),
                &notices,
                &runner,
                &CacheFile::new(root.path().join("cache.json")),
                Found {
                    unread: vec![(file.clone(), false)],
                    ..Found::default()
                },
                bae_app::PendingRegistrations::start().1,
                Box::new(move |_, _| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    Ok(answer.clone())
                }),
                &known,
                again,
            );
            let unused = known.unused().len();
            (
                asked.load(Ordering::SeqCst),
                done.effects,
                notices.take().len(),
                unused,
            )
        };
        let lacks = format!("it cannot be loaded; {NOT_HERE}beside.dll");
        assert_eq!(search(vec![Err(&lacks)], false), (1, 0, 1, 1));
        assert_eq!(search(vec![Err(&lacks)], false), (1, 0, 0, 1));
        assert_eq!(search(vec![Err("SETUP failed (3)")], false), (1, 0, 1, 1));
        assert_eq!(search(vec![Err("SETUP failed (3)")], false), (0, 0, 0, 1));
        let several = vec![Err("SETUP failed (3)"), Ok("Vendor A"), Ok("Vendor B")];
        assert_eq!(search(several, true), (1, 2, 0, 0));
    }

    /// A plug-in file whose effects crash the runner when read: read once
    /// more right away, tried again at the next starts, given up after
    /// three starts in a row crashed (said in a notice each time), tried
    /// again by another runner build. A crash that does not happen again
    /// is passed over, and what was read is kept.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_that_crashed_the_runner_is_tried_again() {
        use bae_aex_host::caps::EffectCaps;
        let root = std::env::temp_dir().join(format!("bae-aex-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Plug-ins");
        bae_aex_host::testing::effect_bundle(&folder.join("Fuse.plugin"), "Vendor Fuse", "Fuse", 1);
        let runner = root.join("runner");
        std::fs::write(&runner, "1").unwrap();
        let cache = root.join("cache/aex-plugins.json");
        let notices = Notices::default();
        let start = |describe: Describe| {
            let registries = AppEffectRegistries {
                definitions: Arc::new(bae_app::Registry::default()),
                effects: Arc::new(bae_app::Registry::default()),
            };
            let done = first_with(
                &registries,
                &notices,
                &runner,
                &CacheFile::new(cache.clone()),
                scan(std::slice::from_ref(&folder)),
                bae_app::PendingRegistrations::start().1,
                describe,
            );
            (done, notices.take())
        };
        let crash = || -> Described {
            Err(RunnerError::Crashed(
                "the plug-in crashed (access violation, 0xC0000005)".into(),
            ))
        };
        // Counts its reads; the first `crashes` of them crash.
        let reading = |crashes: usize| {
            let reads = Arc::new(AtomicUsize::new(0));
            let counted = reads.clone();
            let describe: Describe = Box::new(move |_, _| {
                if counted.fetch_add(1, Ordering::SeqCst) < crashes {
                    crash()
                } else {
                    Ok(vec![Ok(EffectInfo {
                        name: "Fuse".into(),
                        category: "Test".into(),
                        match_name: "Vendor Fuse".into(),
                        caps: EffectCaps::default(),
                        params: Vec::new(),
                        options_button: None,
                        idle: false,
                    })])
                }
            });
            (reads, describe)
        };
        for n in 1..=3 {
            let (reads, describe) = reading(usize::MAX);
            let (done, posted) = start(describe);
            assert_eq!(
                (reads.load(Ordering::SeqCst), done.effects),
                (2, 0),
                "start {n}"
            );
            let said = if n < 3 {
                format!("tried again when BAE next starts ({n} of 3)")
            } else {
                "each of the last 3 times its effects were read (the plug-in crashed (access violation, 0xC0000005)); tried again when the file or BAE changes".to_owned()
            };
            assert!(
                done.problems.iter().any(|p| p.ends_with(&said)),
                "{:?}",
                done.problems
            );
            assert_eq!(posted.len(), 1, "start {n}");
            assert_eq!(
                (posted[0].kind, posted[0].plugin.as_str()),
                (NoticeKind::LoadFailed, "Fuse.plugin")
            );
            let cause = if n < 3 {
                NotLoaded::Crashed
            } else {
                NotLoaded::GaveUp
            };
            assert_eq!(NotLoaded::of(&posted[0].detail), Some(cause));
        }
        let (reads, describe) = reading(usize::MAX);
        let (done, posted) = start(describe);
        assert_eq!(reads.load(Ordering::SeqCst), 0, "given up: not read");
        assert!(
            done.problems.iter().any(|p| p.ends_with(
                "each of the last 3 times its effects were read; tried again when the file or BAE changes"
            )),
            "{:?}",
            done.problems
        );
        assert_eq!(posted.len(), 1);

        // Another runner build: read again; a crash that does not happen
        // again is passed over.
        std::fs::write(&runner, "22").unwrap();
        let (reads, describe) = reading(1);
        let (done, posted) = start(describe);
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(done.effects, 1, "{:?}", done.problems);
        assert!(posted.is_empty());
        // Kept: the next start does not read it, nor does another build.
        for build in ["22", "333"] {
            std::fs::write(&runner, build).unwrap();
            let (reads, describe) = reading(usize::MAX);
            let (done, _) = start(describe);
            assert_eq!(reads.load(Ordering::SeqCst), 0, "{build}");
            assert_eq!(done.effects, 1, "{:?}", done.problems);
        }
        // A cache of another format is not used.
        let text = std::fs::read_to_string(&cache).unwrap();
        let format = |n: u32| format!("\"format\":{n}");
        let (now, before) = (DESCRIPTION_FORMAT, DESCRIPTION_FORMAT - 1);
        let other = text.replacen(&format(now), &format(before), 1);
        assert_ne!(text, other);
        std::fs::write(&cache, other).unwrap();
        let (reads, describe) = reading(0);
        start(describe);
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// macOS lets a downloaded file run once the user allowed it (0x40).
    #[test]
    fn quarantine_blocks_until_the_user_allows_it() {
        assert!(quarantine_blocks("0082;6b22505f;Feishu;"));
        assert!(quarantine_blocks("0081;6b22505f;Safari;"));
        assert!(!quarantine_blocks("00c1;6b22505f;Safari;"));
        let blocked = blocked_message(Path::new("/plug-ins/Fuse.plugin"));
        assert_eq!(NotLoaded::of(&blocked), Some(NotLoaded::Blocked));
        assert!(!quarantine_blocks("not a value"));
    }

    /// The quarantine value is read from the plug-in's own attributes.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_plug_in_macos_blocks_is_found_by_its_attribute() {
        use std::os::unix::ffi::OsStrExt;
        let path = std::env::temp_dir().join(format!("bae-aex-quarantine-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        assert_eq!(blocked_quarantine(&path), None);
        let set = |value: &str| {
            let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
            // SAFETY: NUL-terminated path and name; `value` holds its bytes.
            let r = unsafe {
                libc::setxattr(
                    c.as_ptr(),
                    c"com.apple.quarantine".as_ptr(),
                    value.as_ptr().cast(),
                    value.len(),
                    0,
                    0,
                )
            };
            assert_eq!(r, 0);
        };
        set("0082;6b22505f;Feishu;");
        assert_eq!(
            blocked_quarantine(&path).as_deref(),
            Some("0082;6b22505f;Feishu;")
        );
        set("00c2;6b22505f;Feishu;");
        assert_eq!(blocked_quarantine(&path), None);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn localised_categories_read_as_their_english_names() {
        assert_eq!(
            category("$$$/MediaCore/FiltersAndEffects/Category/Distort=Distort"),
            "Distort"
        );
        assert_eq!(category("Boris FX Mocha"), "Boris FX Mocha");
    }
}

//! Installed AE effects into BAE's effect registries (spec §4.1): found in
//! AE's plug-in folders, described once in a runner (their parameters,
//! cached per file until it changes), registered like BAE's own effects. An
//! effect BAE implements itself keeps BAE's implementation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use bae_aex_host::ipc::{EffectInfo, Runner, RunnerError};
use bae_aex_host::model::effect_def;
use bae_aex_host::scan::{Installed, scan};
use bae_app::Owner;
use bae_plugin::{AppEffectRegistries, Notice, NoticeKind, Notices};
use bae_render::Effect;
use bae_render::effect::registry_id;
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};

use crate::effect::{AexEffect, Plugin};

/// Owner and plug-in id of every AE effect in the registries.
pub const OWNER: &str = bae_aex_host::model::COMPAT_PLUGIN_ID;

/// What a plug-in file's effects set up, as of the file's stamp.
#[derive(Clone, Serialize, Deserialize)]
struct CachedFile {
    stamp: (u64, u64),
    effects: Vec<Result<EffectInfo, String>>,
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

/// The descriptions one runner build gave.
#[derive(Serialize, Deserialize)]
struct Cache {
    #[serde(skip)]
    changed: bool,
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

/// Why a plug-in macOS keeps from running is not loaded, and what to do.
fn blocked_message(path: &Path) -> String {
    format!(
        "{0}: macOS is blocking it (it was downloaded and has not been allowed to run): allow it in System Settings > Privacy & Security, or remove its quarantine with xattr -dr com.apple.quarantine \"{0}\", then restart BAE",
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
            "{}: it crashed BAE's plug-in runner each of the last {times} times its effects were read{why}; tried again when the file or BAE changes",
            path.display()
        )
    } else {
        format!(
            "{}: it crashed BAE's plug-in runner when its effects were read{why}; tried again when BAE next starts ({times} of {CRASHES_BEFORE_GIVING_UP})",
            path.display()
        )
    }
}

/// Size and modification time (ns) of a plug-in file or bundle.
fn stamp(path: &Path) -> (u64, u64) {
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

/// Finds the effects in `folders`, describes those not in the cache at
/// `cache_file` (or described by another build of `runner_exe`) with
/// `runner_exe`, and registers them. Publish the PiPL index before starting
/// any runner so project readers can load individual files. Off the UI thread.
pub fn register_installed(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &Path,
    folders: &[PathBuf],
    registering: bae_app::Registering,
) -> Registered {
    let runner = runner_exe.to_owned();
    register_with(
        registries,
        notices,
        runner_exe,
        cache_file,
        folders,
        registering,
        Box::new(move |path| Runner::start(&runner).and_then(|mut r| r.describe(path))),
    )
}

/// What a runner says a plug-in file's effects set up.
type Described = Result<Vec<Result<EffectInfo, String>>, RunnerError>;

/// Reads a plug-in file's effects (in a runner).
type Describe = Box<dyn Fn(&Path) -> Described + Send + Sync>;

/// [`register_installed`], reading files with `describe`.
fn register_with(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &Path,
    folders: &[PathBuf],
    registering: bae_app::Registering,
    describe: Describe,
) -> Registered {
    let (found, skipped) = scan(folders);
    let done = Registered {
        problems: skipped,
        ..Registered::default()
    };
    let runner = stamp(runner_exe);
    let cache = match std::fs::read(cache_file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Cache>(&b).ok())
    {
        Some(c) if c.runner == runner => c,
        // Another runner build describes again (files that crashed the
        // last one too).
        found => {
            let (crashes, blocked) = found.map(|c| (c.crashes, c.blocked)).unwrap_or_default();
            Cache {
                changed: false,
                runner,
                files: BTreeMap::new(),
                crashes,
                blocked,
            }
        }
    };
    let mut files: BTreeMap<PathBuf, Vec<Installed>> = BTreeMap::new();
    for f in found {
        files.entry(f.path.clone()).or_default().push(f);
    }
    let learned = Arc::new(crate::learned::Learned::load(
        cache_file.with_file_name("aex-learned.json"),
    ));
    let scan = Arc::new(Scan {
        registries: registries.clone(),
        notices: notices.clone(),
        runner: runner_exe.to_owned(),
        describe,
        cache: Mutex::new(cache),
        learned,
        done: Mutex::new(done),
    });
    registering.run(files.into_iter().map(|(path, effects)| {
        let names = effects
            .iter()
            .map(|e| e.descriptor.match_name.as_str().to_owned())
            .collect();
        let scan = scan.clone();
        (names, move || scan.register_file(path, effects))
    }));
    let cache = scan.cache.lock();
    if cache.changed
        && let Ok(bytes) = serde_json::to_vec(&*cache)
    {
        if let Some(dir) = cache_file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(cache_file, bytes);
    }
    std::mem::take(&mut *scan.done.lock())
}

struct Scan {
    registries: AppEffectRegistries,
    notices: Notices,
    runner: PathBuf,
    describe: Describe,
    cache: Mutex<Cache>,
    learned: Arc<crate::learned::Learned>,
    done: Mutex<Registered>,
}

impl Scan {
    fn register_file(&self, path: PathBuf, effects: Vec<Installed>) {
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
        let described = match cache.files.get(&path) {
            // A failure from before macOS's block was known is tried again.
            Some(c)
                if c.stamp == stamp
                    && !(blocked.is_some() && c.effects.iter().all(|e| e.is_err())) =>
            {
                c.effects.clone()
            }
            _ if blocked.is_none() && crashed >= CRASHES_BEFORE_GIVING_UP => {
                let message = crash_message(&path, None, crashed);
                not_loaded = Some(message.clone());
                vec![Err(message)]
            }
            _ if blocked.is_some() && cache.blocked.get(&path) == blocked.as_ref() => {
                vec![Err(blocked_message(&path))]
            }
            _ => {
                // A project reader must be able to describe a different file
                // while this runner is loading its plug-in.
                let described = MutexGuard::unlocked(&mut cache, || {
                    let first = (self.describe)(&path);
                    // A crash that does not happen again is passed over (a
                    // quarantined file would only hang again, and so would
                    // a plug-in that did not answer: it is tried next start).
                    match (&first, &blocked) {
                        (Err(e @ RunnerError::Crashed(why)), None) if !e.timed_out() => {
                            tracing::warn!(
                                "AE plug-in {}: the runner crashed reading its effects ({why}); reading them once more",
                                path.display()
                            );
                            (self.describe)(&path)
                        }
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
                    let effects = described
                        .unwrap_or_else(|e| vec![Err(e.to_string())])
                        .into_iter()
                        .map(|r| r.map_err(|e| format!("{}: {e}", path.display())))
                        .collect::<Vec<_>>();
                    cache.files.insert(
                        path.clone(),
                        CachedFile {
                            stamp,
                            effects: effects.clone(),
                        },
                    );
                    effects
                }
            }
        };
        if blocked.is_some() && cache.blocked.contains_key(&path) {
            not_loaded = Some(blocked_message(&path));
        }
        drop(cache);
        if let Some(detail) = not_loaded {
            self.notices.post(Notice {
                kind: NoticeKind::LoadFailed,
                plugin: path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                detail,
            });
        }
        for installed in effects {
            // A file that could not be described has one error for all.
            let entry = described
                .get(installed.effect as usize)
                .or(described.first().filter(|r| r.is_err()));
            let info = match entry {
                Some(Ok(info)) => info,
                Some(Err(e)) => {
                    self.done.lock().problems.push(e.clone());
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
                    self.done.lock().problems.push(e);
                }
            }
        }
    }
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
    let ours = |d: &bae_model::EffectDef| d.plugin.as_ref().is_some_and(|p| p.id == OWNER);
    if registries.definitions.get(&id).is_some_and(|d| !ours(&d)) {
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
    Plugin::track(&plugin);
    let effect: Arc<dyn Effect> = Arc::new(AexEffect::new(
        def.clone(),
        plugin,
        info.params.clone(),
        info.caps,
    ));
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
mod tests {
    use super::*;

    /// A plug-in that hangs when its effects are read (its runner is
    /// stopped as not answering) is read once, not again right away; it
    /// is said not to be loaded, and the scan goes on to the next file.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_plugin_that_hangs_is_not_read_again_and_the_scan_goes_on() {
        use std::sync::atomic::{AtomicUsize, Ordering};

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
        let describe: Describe = Box::new(move |path| {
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
                idle: false,
            })])
        });
        let notices = Notices::default();
        let registries = AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let done = register_with(
            &registries,
            &notices,
            &runner,
            &root.join("cache/aex-plugins.json"),
            std::slice::from_ref(&folder),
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

    /// A plug-in file whose effects crash the runner when read: read once
    /// more right away, tried again at the next starts, given up after
    /// three starts in a row crashed (said in a notice each time), tried
    /// again by another runner build. A crash that does not happen again
    /// is passed over, and what was read is kept.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_that_crashed_the_runner_is_tried_again() {
        use std::sync::atomic::{AtomicUsize, Ordering};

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
            let done = register_with(
                &registries,
                &notices,
                &runner,
                &cache,
                std::slice::from_ref(&folder),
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
            let describe: Describe = Box::new(move |_| {
                if counted.fetch_add(1, Ordering::SeqCst) < crashes {
                    crash()
                } else {
                    Ok(vec![Ok(EffectInfo {
                        name: "Fuse".into(),
                        category: "Test".into(),
                        match_name: "Vendor Fuse".into(),
                        caps: EffectCaps::default(),
                        params: Vec::new(),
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
        // Kept: the next start does not read it.
        let (reads, describe) = reading(usize::MAX);
        let (done, _) = start(describe);
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert_eq!(done.effects, 1, "{:?}", done.problems);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// macOS lets a downloaded file run once the user allowed it (0x40).
    #[test]
    fn quarantine_blocks_until_the_user_allows_it() {
        assert!(quarantine_blocks("0082;6b22505f;Feishu;"));
        assert!(quarantine_blocks("0081;6b22505f;Safari;"));
        assert!(!quarantine_blocks("00c1;6b22505f;Safari;"));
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

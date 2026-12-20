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

/// The descriptions one runner build gave.
#[derive(Serialize, Deserialize)]
struct Cache {
    #[serde(skip)]
    changed: bool,
    runner: (u64, u64),
    files: BTreeMap<PathBuf, CachedFile>,
    /// Plug-in files that crashed the runner when described, and their
    /// stamp then: not described again (by any runner build) until the
    /// file changes.
    #[serde(default)]
    crashed: BTreeMap<PathBuf, (u64, u64)>,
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
        // Another runner build describes again, but for the files that
        // crashed it.
        found => {
            let (crashed, blocked) = found.map(|c| (c.crashed, c.blocked)).unwrap_or_default();
            Cache {
                changed: false,
                runner,
                files: BTreeMap::new(),
                crashed,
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
    cache: Mutex<Cache>,
    learned: Arc<crate::learned::Learned>,
    done: Mutex<Registered>,
}

impl Scan {
    fn register_file(&self, path: PathBuf, effects: Vec<Installed>) {
        let stamp = stamp(&path);
        let blocked = blocked_quarantine(&path);
        let mut cache = self.cache.lock();
        let described = match cache.files.get(&path) {
            // A failure from before macOS's block was known is tried again.
            Some(c)
                if c.stamp == stamp
                    && !(blocked.is_some() && c.effects.iter().all(|e| e.is_err())) =>
            {
                c.effects.clone()
            }
            _ if blocked.is_none() && cache.crashed.get(&path) == Some(&stamp) => {
                vec![Err(format!(
                    "{}: it crashed when described; tried again when the file changes",
                    path.display()
                ))]
            }
            _ if blocked.is_some() && cache.blocked.get(&path) == blocked.as_ref() => {
                vec![Err(blocked_message(&path))]
            }
            _ => {
                // A project reader must be able to describe a different file
                // while this runner is loading its plug-in.
                let described = MutexGuard::unlocked(&mut cache, || {
                    Runner::start(&self.runner).and_then(|mut r| r.describe(&path))
                });
                cache.changed = true;
                // A quarantined file the user has not allowed hangs in
                // macOS's check when it is loaded.
                if let (Err(RunnerError::Crashed(_)), Some(value)) = (&described, &blocked) {
                    cache.blocked.insert(path.clone(), value.clone());
                    vec![Err(blocked_message(&path))]
                } else {
                    cache.blocked.remove(&path);
                    if matches!(described, Err(RunnerError::Crashed(_))) {
                        cache.crashed.insert(path.clone(), stamp);
                    } else {
                        cache.crashed.remove(&path);
                    }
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
        let report_block = blocked.is_some() && cache.blocked.contains_key(&path);
        drop(cache);
        if report_block {
            self.notices.post(Notice {
                kind: NoticeKind::LoadFailed,
                plugin: path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                detail: blocked_message(&path),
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

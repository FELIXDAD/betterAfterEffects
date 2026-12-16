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
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::Effect;
use bae_render::effect::registry_id;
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
    runner: (u64, u64),
    files: BTreeMap<PathBuf, CachedFile>,
    /// Plug-in files that crashed the runner when described, and their
    /// stamp then: not described again (by any runner build) until the
    /// file changes.
    #[serde(default)]
    crashed: BTreeMap<PathBuf, (u64, u64)>,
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
/// `runner_exe`, and registers them. Blocking: run it off the UI thread.
pub fn register_installed(
    registries: &AppEffectRegistries,
    notices: &Notices,
    runner_exe: &Path,
    cache_file: &Path,
    folders: &[PathBuf],
) -> Registered {
    let (found, skipped) = scan(folders);
    let mut done = Registered {
        problems: skipped,
        ..Registered::default()
    };
    let runner = stamp(runner_exe);
    let mut cache = match std::fs::read(cache_file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Cache>(&b).ok())
    {
        Some(c) if c.runner == runner => c,
        // Another runner build describes again, but for the files that
        // crashed it.
        found => Cache {
            runner,
            files: BTreeMap::new(),
            crashed: found.map(|c| c.crashed).unwrap_or_default(),
        },
    };
    let mut files: BTreeMap<PathBuf, Vec<Installed>> = BTreeMap::new();
    for f in found {
        files.entry(f.path.clone()).or_default().push(f);
    }
    let learned = Arc::new(crate::learned::Learned::load(
        cache_file.with_file_name("aex-learned.json"),
    ));
    let mut changed = false;
    for (path, effects) in files {
        let stamp = stamp(&path);
        let described = match cache.files.get(&path) {
            Some(c) if c.stamp == stamp => c.effects.clone(),
            _ if cache.crashed.get(&path) == Some(&stamp) => vec![Err(format!(
                "{}: it crashed when described; tried again when the file changes",
                path.display()
            ))],
            _ => {
                let described = Runner::start(runner_exe).and_then(|mut r| r.describe(&path));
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
                changed = true;
                effects
            }
        };
        for installed in effects {
            // A file that could not be described has one error for all.
            let entry = described
                .get(installed.effect as usize)
                .or(described.first().filter(|r| r.is_err()));
            let info = match entry {
                Some(Ok(info)) => info,
                Some(Err(e)) => {
                    done.problems.push(e.clone());
                    continue;
                }
                None => continue,
            };
            let name = installed.descriptor.match_name.as_str();
            match register(registries, notices, runner_exe, &installed, info, &learned) {
                Ok(true) => {
                    tracing::debug!("AE plug-in effect {name} registered");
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
                    done.problems.push(e);
                }
            }
        }
    }
    if changed && let Ok(bytes) = serde_json::to_vec(&cache) {
        if let Some(dir) = cache_file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(cache_file, bytes);
    }
    done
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
    registries
        .definitions
        .replace(owner.clone(), id.as_str(), Arc::new(def))
        .map_err(|e| format!("{name}: {e}"))?;
    registries
        .effects
        .replace(owner, id.as_str(), effect)
        .map_err(|e| format!("{name}: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localised_categories_read_as_their_english_names() {
        assert_eq!(
            category("$$$/MediaCore/FiltersAndEffects/Category/Distort=Distort"),
            "Distort"
        );
        assert_eq!(category("Boris FX Mocha"), "Boris FX Mocha");
    }
}

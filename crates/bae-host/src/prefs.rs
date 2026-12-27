//! The user's preferences when a program starts, with or without a window: reading them,
//! and putting into effect those that are the whole process's (how much memory and GPU
//! memory it takes, whose effects BAE draws itself, hardware decoding).

use std::sync::Arc;

use bae_platform::AppDirs;
use bae_platform::settings::LoadStatus;
use bae_prefs::{Preferences, PrefsStore, keys};

/// The preferences in the user's folder.
pub fn open(dirs: &AppDirs) -> PrefsStore {
    let (store, status) = PrefsStore::open(dirs.config_file(bae_prefs::FILE_NAME));
    // First launch: the scripting preferences come from After Effects.
    if status == LoadStatus::Missing {
        crate::ae_prefs::import_scripting(&store);
    }
    // The name, the language, the fonts … are the same in all our programs.
    store.with_common(&dirs.common_config)
}

/// Puts `prefs` into effect, and each change of them from now on.
pub fn apply(prefs: &Arc<PrefsStore>) {
    // Preferences ▸ Memory & CPU ▸ Maximum GPU Memory Usage.
    let gpu_percent = |p: &Preferences| p.int(keys::MAX_GPU_MEMORY_PERCENT).clamp(0, 100) as u32;
    bae_media::memory::set_max_percent(gpu_percent(&prefs.current()));
    prefs.subscribe(move |p| bae_media::memory::set_max_percent(gpu_percent(p)));
    // RAM Reserved for Other Applications: a Mac's GPU takes its memory from the same.
    if let Some(installed) = bae_platform::memory::total_bytes() {
        prefs.update_capacity(Some(installed), None);
        let ram = move |p: &Preferences| {
            let reserved = p.int(keys::RAM_RESERVED_GB).max(0) as u64;
            installed.saturating_sub(reserved << 30)
        };
        bae_media::memory::set_ram_for_bae(ram(&prefs.current()));
        prefs.subscribe(move |p| bae_media::memory::set_ram_for_bae(ram(p)));
    }
    // Preferences ▸ Previews ▸ Plug-ins: whose effects BAE draws itself.
    let draw = |p: &Preferences| {
        for replacement in bae_aex::catalog::REPLACEMENTS {
            bae_aex::catalog::draw(replacement, p.bool(replacement.setting));
        }
    };
    draw(&prefs.current());
    prefs.subscribe(draw);
    // (At the start only.)
    #[cfg(windows)]
    bae_media::media_foundation::set_hardware_decoding(
        prefs
            .current()
            .bool("import.enable_hardware_accelerated_decoding"),
    );
}

#[cfg(test)]
mod tests {
    /// What BAE draws for plug-ins can be given back to them: each has its setting, which
    /// is on.
    #[test]
    fn every_replacement_has_its_setting() {
        let prefs = bae_prefs::Preferences::default();
        for replacement in bae_aex::catalog::REPLACEMENTS {
            assert!(prefs.bool(replacement.setting), "{}", replacement.name);
        }
    }
}

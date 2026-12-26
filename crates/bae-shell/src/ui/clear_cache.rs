//! AE 26's Clear Disk Cache and Clear 3D Cache dialogs: Edit ▸ Purge ▸ All
//! Cache..., All Memory & Disk Cache..., All Disk Cache... and All 3D Cache...,
//! and the Preferences buttons Empty All Caches... (Startup & Repair), Empty
//! Disk Cache... (Media & Disk Cache) and Empty 3D Cache... (3D) ask with them
//! before anything is deleted. BAE keeps one cache for all its versions, so
//! "for all versions" is on and cannot be turned off (AE shows it the same way).

use std::sync::Arc;

use bae_app::Resources;
use bae_ui::dialog;

use crate::i18n::tr;

/// The Preferences buttons that ask with this dialog.
pub const SETTINGS_BUTTONS: [&str; 3] = [
    "startup_repair.empty_all_caches",
    "disk.empty_disk_cache",
    "3d.empty_3d_cache",
];

/// What is emptied after OK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purge {
    /// All Cache... / Empty All Caches...: image memory, the disk cache, the
    /// conformed media cache and the 3D cache.
    All,
    /// All Memory & Disk Cache..., All Disk Cache..., Empty Disk Cache...
    /// (the memory, when asked for, is emptied by the menu item itself).
    Disk,
    /// All 3D Cache... / Empty 3D Cache...: the models read and the extruded
    /// solids.
    ThreeD,
}

impl Purge {
    /// Edit ▸ Purge's item (its `what`) or a Preferences button.
    pub fn of(what: &str) -> Option<Self> {
        Some(match what {
            "all_caches" | "startup_repair.empty_all_caches" => Self::All,
            "disk_cache" | "memory_and_disk_cache" | "disk.empty_disk_cache" => Self::Disk,
            "3d_cache" | "3d.empty_3d_cache" => Self::ThreeD,
            _ => return None,
        })
    }

    fn three_d(self) -> bool {
        self == Self::ThreeD
    }
}

pub const CLEAR_DISK_CACHE: &str = "Clear Disk Cache";
pub const CLEAR_3D_CACHE: &str = "Clear 3D Cache";
pub const DELETE_DISK_CACHE: &str =
    "Are you sure you want to delete all files ({size}) from your disk cache?";
pub const DELETE_3D_CACHE: &str =
    "Are you sure you want to delete all files ({size}) from your 3D cache?";
pub const ALL_VERSIONS_DISK: &str = "Clear disk cache for all versions.";
pub const ALL_VERSIONS_3D: &str = "Clear 3D cache for all versions.";

/// The dialog while it is open.
#[derive(Debug)]
pub struct ClearCache {
    purge: Purge,
    /// From Preferences: the folders are the ones set there (not yet OK'd).
    from_settings: bool,
    /// The size named in the question, measured when the dialog opens.
    bytes: Option<u64>,
}

impl ClearCache {
    pub fn new(purge: Purge, from_settings: bool) -> Self {
        Self {
            purge,
            from_settings,
            bytes: None,
        }
    }

    pub fn purge(&self) -> Purge {
        self.purge
    }

    pub fn in_settings(&self) -> bool {
        self.from_settings
    }

    /// Draws the dialog; `Some(true)` on OK (or Enter), `Some(false)` on
    /// Cancel (or Esc, or the title bar's close button).
    pub fn show(&mut self, ctx: &egui::Context, resources: &Resources) -> Option<bool> {
        let three_d = self.purge.three_d();
        let bytes = *self
            .bytes
            .get_or_insert_with(|| cache_bytes(three_d, resources));
        let id = egui::Id::new("bae.clear-cache");
        let (title, question, versions) = if three_d {
            (CLEAR_3D_CACHE, DELETE_3D_CACHE, ALL_VERSIONS_3D)
        } else {
            (CLEAR_DISK_CACHE, DELETE_DISK_CACHE, ALL_VERSIONS_DISK)
        };
        let shown = dialog::window(ctx, id, tr(title), |ui| {
            ui.label(tr(question).replace("{size}", &size(bytes)));
            ui.add_enabled(false, egui::Checkbox::new(&mut true, tr(versions)));
            dialog::buttons(ui, true)
        });
        match shown {
            Some(dialog::Outcome::Ok) => Some(true),
            Some(dialog::Outcome::Cancel) => Some(false),
            Some(dialog::Outcome::None) => None,
            None => dialog::closed_by_title_bar(ctx, id).then_some(false),
        }
    }
}

/// The disk cache's or the 3D cache's size in bytes.
fn cache_bytes(three_d: bool, resources: &Resources) -> u64 {
    if three_d {
        bae_render::model::cache_bytes()
    } else {
        resources
            .get::<Arc<bae_ui_motion::disk_frames::DiskFrames>>()
            .map_or(0, |cache| cache.stored_bytes())
    }
}

/// "16 KB", "2.3 MB" (AE counts small caches, even empty ones, in KB).
fn size(n: u64) -> String {
    const K: f64 = 1024.0;
    let b = n as f64;
    if b < K * K {
        format!("{:.0} KB", b / K)
    } else if b < K * K * K {
        format!("{:.1} MB", b / (K * K))
    } else {
        format!("{:.1} GB", b / (K * K * K))
    }
}

/// Empties what `purge` names after OK: `prefs` set the folders, `cache_root`
/// is the app's cache folder (the media cache's default place).
pub fn clear(
    purge: Purge,
    resources: &Resources,
    prefs: &bae_prefs::Preferences,
    cache_root: Option<&std::path::Path>,
) {
    if purge != Purge::ThreeD
        && let Some(cache) = resources.get::<Arc<bae_ui_motion::disk_frames::DiskFrames>>()
    {
        cache.clear_folder(prefs);
    }
    if purge != Purge::Disk {
        bae_render::model::purge();
    }
    if purge == Purge::All
        && let (Some(media), Some(root)) = (
            resources.get::<Arc<bae_media::conform::ConformedAudio>>(),
            cache_root,
        )
    {
        media.clean(crate::shell::media_folders(prefs, root));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_aes() {
        assert_eq!(size(0), "0 KB");
        assert_eq!(size(16 * 1024 + 100), "16 KB");
        assert_eq!(size(5 << 20), "5.0 MB");
        assert_eq!(size(3 << 30), "3.0 GB");
    }
}

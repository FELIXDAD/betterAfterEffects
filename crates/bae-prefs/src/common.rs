//! Settings the programs have in common: who the user is and how they like to see things
//! need not be set in BAE, BAI and BPR each.
//!
//! They are in a file of their own, [`FILE_NAME`] in BAE's config folder, which appears
//! when one of them is changed for the first time. Until then BAE's own preferences say
//! what they are. Every program also keeps them in its own file (an older BAE reads only
//! that). Programs that run at the same time write only what was changed in them, and
//! read again what another one changed ([`PrefsStore::refresh_common`]).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use bae_platform::{SettingsFile, VersionedSettings};
use serde_json::{Map, Value};

use crate::{CUSTOM_SKINS, Preferences, PrefsStore, keys};

/// File name in BAE's config folder.
pub const FILE_NAME: &str = "common.json";

/// The settings' keys.
pub const KEYS: &[&str] = &[
    keys::LANGUAGE,
    keys::COLOR_THEME,
    keys::SKIN,
    "appearance.use_accessible_contrast",
    // Working together: the name, and what is shown of whom.
    keys::COLLABORATOR_NAME,
    keys::SHOW_POINTERS,
    keys::SHARE_POINTER,
    // (Two programs may have the same shared folder open.)
    keys::CLEAN_DEPARTED,
    keys::DEPARTED_DAYS,
    // Fonts.
    keys::SHOW_ENGLISH_FONT_NAMES,
    "type.font_preview_size",
    "type.recent_fonts_count",
    "type.do_not_warn_missing_fonts",
];

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct Data(Map<String, Value>);

impl VersionedSettings for Data {
    const KIND: &'static str = "bae-common-settings";
    const VERSION: u32 = 1;
}

/// Where a store has them.
pub(crate) struct Common {
    file: SettingsFile<Data>,
    /// BAE's preferences, for as long as there is no such file.
    before: PathBuf,
    /// The file as it was read or written last.
    seen: Mutex<Option<SystemTime>>,
}

/// The `data` of a settings file. Looks only: what cannot be read stays where it is, it is
/// another program's.
fn data_of(path: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(&text)
        .ok()?
        .get_mut("data")?
        .take()
    {
        Value::Object(data) => Some(data),
        _ => None,
    }
}

impl Common {
    fn changed_at(&self) -> Option<SystemTime> {
        let meta = std::fs::metadata(self.file.path()).ok()?;
        meta.modified().ok()
    }

    fn read(&self) -> Option<Map<String, Value>> {
        *self.seen.lock().unwrap() = self.changed_at();
        data_of(self.file.path())
    }
}

impl Preferences {
    fn common_value(&self, key: &str) -> Option<&Value> {
        if key == CUSTOM_SKINS {
            self.extra.get(key)
        } else {
            self.values.get(key)
        }
    }

    fn take_common(&mut self, from: &Map<String, Value>) {
        for key in KEYS {
            if let Some(value) = from.get(*key) {
                self.set(key, value.clone());
            }
        }
        if let Some(skins) = from.get(CUSTOM_SKINS) {
            self.extra.insert(CUSTOM_SKINS.to_owned(), skins.clone());
        }
    }
}

impl PrefsStore {
    /// This store with the settings in [`KEYS`] from and to `folder`, BAE's config folder.
    pub fn with_common(mut self, folder: &Path) -> Self {
        let common = Common {
            file: SettingsFile::new(folder.join(FILE_NAME)),
            before: folder.join(crate::FILE_NAME),
            seen: Mutex::default(),
        };
        if let Some(values) = common.read().or_else(|| data_of(&common.before)) {
            let mut prefs = (*self.current()).clone();
            prefs.take_common(&values);
            *self.current.write().unwrap() = std::sync::Arc::new(prefs);
        }
        self.common = Some(common);
        self
    }

    /// Takes over what another program changed since. Reads the disk: not on the UI thread.
    pub fn refresh_common(&self) {
        let Some(common) = &self.common else {
            return;
        };
        if common.changed_at() == *common.seen.lock().unwrap() {
            return;
        }
        if let Some(values) = common.read() {
            let mut prefs = (*self.current()).clone();
            prefs.take_common(&values);
            self.publish(prefs);
        }
    }

    /// Writes the common settings that are not as they were `before`, and leaves the
    /// others as the file has them now.
    pub(crate) fn save_common(&self, before: &Preferences) -> std::io::Result<()> {
        let Some(common) = &self.common else {
            return Ok(());
        };
        let now = self.current();
        let all = || KEYS.iter().copied().chain([CUSTOM_SKINS]);
        let changed = |key: &&str| before.common_value(key) != now.common_value(key);
        if !all().any(|key| changed(&key)) {
            return Ok(());
        }
        let stored = data_of(common.file.path());
        // The first time all of them: from now on this file says what they are.
        let first = stored.is_none();
        let mut data = stored.unwrap_or_default();
        for key in all().filter(|key| first || changed(key)) {
            match now.common_value(key) {
                Some(value) => data.insert(key.to_owned(), value.clone()),
                None => data.remove(key),
            };
        }
        common.file.save(&Data(data))?;
        *common.seen.lock().unwrap() = common.changed_at();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(home: &Path, program: &str) -> PrefsStore {
        let folder = home.join(program);
        PrefsStore::open(folder.join(crate::FILE_NAME))
            .0
            .with_common(&home.join("bae"))
    }

    fn set(store: &PrefsStore, key: &str, value: impl Into<Value>) {
        let mut prefs = (*store.current()).clone();
        assert!(prefs.set(key, value), "{key}");
        store.set(prefs).unwrap();
    }

    #[test]
    fn every_key_is_a_setting() {
        for key in KEYS {
            assert!(crate::schema::find(key).is_some(), "{key}");
        }
    }

    /// The name and language set in one are there in the others, what is a program's own
    /// is not; BAE's file stays BAE's.
    #[test]
    fn what_is_set_in_one_program_is_set_in_all() {
        let home = tempfile::tempdir().unwrap();
        // BAE before there were others.
        let (bae, _) = PrefsStore::open(home.path().join("bae").join(crate::FILE_NAME));
        set(&bae, keys::COLLABORATOR_NAME, "Xiaolin");
        set(&bae, keys::LEVELS_OF_UNDO, 40);
        let bai = open(home.path(), "bai");
        assert_eq!(bai.current().str(keys::COLLABORATOR_NAME), "Xiaolin");
        assert_ne!(bai.current().int(keys::LEVELS_OF_UNDO), 40);
        assert!(!home.path().join("bae").join(FILE_NAME).exists());

        set(&bai, keys::LANGUAGE, "zh-CN");
        let bpr = open(home.path(), "bpr");
        assert_eq!(bpr.current().str(keys::LANGUAGE), "zh-CN");
        assert_eq!(bpr.current().str(keys::COLLABORATOR_NAME), "Xiaolin");
        let bae = open(home.path(), "bae");
        assert_eq!(bae.current().str(keys::LANGUAGE), "zh-CN");
        assert_eq!(bae.current().int(keys::LEVELS_OF_UNDO), 40);
    }

    /// BAI on its own leaves no preferences of BAE behind: BAE's first start is one.
    #[test]
    fn a_pack_without_bae_does_not_start_it() {
        let home = tempfile::tempdir().unwrap();
        set(&open(home.path(), "bai"), keys::COLLABORATOR_NAME, "A");
        assert!(!home.path().join("bae").join(crate::FILE_NAME).exists());
        let (_, status) = PrefsStore::open(home.path().join("bae").join(crate::FILE_NAME));
        assert_eq!(status, bae_platform::settings::LoadStatus::Missing);
        let bae = open(home.path(), "bae");
        assert_eq!(bae.current().str(keys::COLLABORATOR_NAME), "A");
    }

    /// Two that run at the same time do not undo each other's.
    #[test]
    fn programs_that_run_together_keep_each_others_changes() {
        let home = tempfile::tempdir().unwrap();
        let (bae, bpr) = (open(home.path(), "bae"), open(home.path(), "bpr"));
        set(&bae, keys::COLLABORATOR_NAME, "A");
        set(&bpr, keys::LANGUAGE, "en");
        // BAE does not know yet, and saves something else, of its own and of these.
        set(&bae, keys::LEVELS_OF_UNDO, 50);
        set(
            &bae,
            keys::SHOW_POINTERS,
            !bae.current().bool(keys::SHOW_POINTERS),
        );
        let again = open(home.path(), "bai");
        assert_eq!(again.current().str(keys::LANGUAGE), "en");
        assert_eq!(again.current().str(keys::COLLABORATOR_NAME), "A");

        // (A file's time may be as coarse as a second; the one here was read before.)
        *bae.common.as_ref().unwrap().seen.lock().unwrap() = None;
        let before = bae.generation();
        bae.refresh_common();
        assert_eq!(bae.current().str(keys::LANGUAGE), "en");
        assert_eq!(bae.current().int(keys::LEVELS_OF_UNDO), 50);
        assert_eq!(bae.generation(), before + 1);
        bae.refresh_common();
        assert_eq!(bae.generation(), before + 1, "nothing new");
    }

    /// A file that cannot be read is none, and is left alone until something is set.
    #[test]
    fn a_damaged_file_is_not_in_the_way() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("bae").join(FILE_NAME);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{ \"kind\"").unwrap();
        let bai = open(home.path(), "bai");
        assert_eq!(*bai.current(), Preferences::default());
        assert!(file.exists());
        set(&bai, keys::COLLABORATOR_NAME, "A");
        assert_eq!(
            open(home.path(), "bpr")
                .current()
                .str(keys::COLLABORATOR_NAME),
            "A"
        );
    }
}

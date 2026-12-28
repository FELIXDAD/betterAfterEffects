//! What plug-ins keep in AE's preferences (the AEGP Persistent Data suite), by section and
//! key. As in AE (26.2.1) everything is kept as text: a number asked for as text is its
//! digits, a text asked for as a number is the number it begins with, 0 without one.
//!
//! It is there again after BAE was ended: in the file BAE names
//! ([`bae_aex_host::ipc::PREFERENCES_ENV`]), which every plug-in's process reads and writes.
//! Without one it is there while this process runs; so is what cannot be saved. What other
//! plug-ins keep in the file is never lost: it is written only when it was read.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use serde_json::{Map, Value};

/// Section and key.
pub(super) type Key = (Vec<u8>, Vec<u8>);

#[derive(Default)]
struct Kept {
    values: BTreeMap<Key, Vec<u8>>,
    /// When the file was as `values` are, and how long it was.
    read: Option<(SystemTime, u64)>,
    /// What was changed and is not in the file; `None`: it was removed.
    unsaved: BTreeMap<Key, Option<Vec<u8>>>,
    /// Somebody was told that something is wrong with the file.
    said: bool,
}

/// How the file was found.
#[derive(Debug, PartialEq)]
enum Found {
    /// It was read, or there is none yet.
    Fine,
    /// It is there, and cannot be read now.
    Closed,
    /// It has something else in it than preferences.
    Broken,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept {
    values: BTreeMap::new(),
    read: None,
    unsaved: BTreeMap::new(),
    said: false,
});

static FILE: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os(bae_aex_host::ipc::PREFERENCES_ENV).map(PathBuf::from));

/// Bytes as text and back: each is the character of its number.
fn text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| char::from(*b)).collect()
}

fn bytes(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(c).unwrap_or(b'?'))
        .collect()
}

fn parse(file: &str) -> Option<BTreeMap<Key, Vec<u8>>> {
    let sections: Map<String, Value> = serde_json::from_str(file).ok()?;
    let mut values = BTreeMap::new();
    for (section, keys) in &sections {
        for (key, value) in keys.as_object()? {
            values.insert((bytes(section), bytes(key)), bytes(value.as_str()?));
        }
    }
    Some(values)
}

fn written(values: &BTreeMap<Key, Vec<u8>>) -> String {
    let mut sections = Map::new();
    for ((section, key), value) in values {
        let section = sections
            .entry(text(section))
            .or_insert_with(|| Map::new().into());
        if let Some(keys) = section.as_object_mut() {
            keys.insert(text(key), text(value).into());
        }
    }
    Value::Object(sections).to_string()
}

impl Kept {
    /// Reads `file` when it is another than the last one read.
    fn look(&mut self, file: &Path) -> Found {
        let now = match std::fs::metadata(file) {
            Ok(m) => m.modified().ok().map(|at| (at, m.len())),
            Err(e) if e.kind() == ErrorKind::NotFound => return Found::Fine,
            Err(e) => return self.wrong(&e.to_string(), Found::Closed),
        };
        if now.is_some() && now == self.read {
            return Found::Fine;
        }
        match std::fs::read(file) {
            Ok(bytes) => match std::str::from_utf8(&bytes).ok().and_then(parse) {
                Some(values) => {
                    (self.values, self.read) = (values, now);
                    self.on_top();
                    Found::Fine
                }
                None => self.wrong("it has something else in it", Found::Broken),
            },
            Err(e) => self.wrong(&e.to_string(), Found::Closed),
        }
    }

    /// Says once that something is wrong with the file.
    fn wrong(&mut self, why: &str, found: Found) -> Found {
        if !std::mem::replace(&mut self.said, true) {
            eprintln!("bae-aex-runner: the preferences of plug-ins could not be read: {why}");
        }
        found
    }

    /// What is not in the file goes on top of what is.
    fn on_top(&mut self) {
        for (key, value) in &self.unsaved {
            match value {
                Some(value) => self.values.insert(key.clone(), value.clone()),
                None => self.values.remove(key),
            };
        }
    }

    fn save(&mut self, file: &Path) -> std::io::Result<()> {
        // (The other processes see the old one or the new one, never half of it.)
        let new = file.with_extension(format!("{}.new", std::process::id()));
        std::fs::write(&new, written(&self.values))?;
        if let Err(e) = std::fs::rename(&new, file) {
            let _ = std::fs::remove_file(&new);
            return Err(e);
        }
        let is = std::fs::metadata(file)?;
        self.read = Some((is.modified()?, is.len()));
        self.unsaved.clear();
        Ok(())
    }

    /// Changes `key` in `file` too, one process at a time. Where that cannot be done without
    /// losing what others keep there, only here.
    fn change(&mut self, file: &Path, key: Key, value: Option<Vec<u8>>) {
        self.unsaved.insert(key, value);
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let lock = std::fs::File::create(file.with_extension("lock"));
        let locked = lock.and_then(|lock| lock.lock().map(|()| lock));
        let found = self.look(file);
        self.on_top();
        let saved = match (locked, found) {
            (Err(e), _) => Err(e),
            (Ok(_), Found::Closed) => return,
            (Ok(_lock), Found::Broken) => aside(file).and_then(|()| self.save(file)),
            (Ok(_lock), Found::Fine) => self.save(file),
        };
        // (The lock goes with its file.)
        if let Err(e) = saved {
            eprintln!("bae-aex-runner: the preferences of plug-ins were not saved: {e}");
        }
    }
}

/// Keeps `file`, which nobody can read, under another name.
fn aside(file: &Path) -> std::io::Result<()> {
    let names = (1..100).map(|n| match n {
        1 => file.with_extension("bad"),
        n => file.with_extension(format!("{n}.bad")),
    });
    let mut free = names.filter(|name| !name.exists());
    let to = free.next().ok_or(ErrorKind::AlreadyExists)?;
    std::fs::rename(file, to)
}

/// What is kept now.
fn kept() -> MutexGuard<'static, Kept> {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(file) = &*FILE {
        kept.look(file);
    }
    kept
}

fn change(key: Key, value: Option<Vec<u8>>) {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    match &*FILE {
        Some(file) => kept.change(file, key, value),
        None => {
            kept.unsaved.insert(key, value);
            kept.on_top();
        }
    }
}

pub(super) fn get(key: &Key) -> Option<Vec<u8>> {
    kept().values.get(key).cloned()
}

pub(super) fn set(key: Key, value: Vec<u8>) {
    if get(&key).as_ref() != Some(&value) {
        change(key, Some(value));
    }
}

pub(super) fn remove(key: &Key) {
    if get(key).is_some() {
        change(key.clone(), None);
    }
}

/// The keys of `section`.
pub(super) fn keys(section: &[u8]) -> Vec<Vec<u8>> {
    let kept = kept();
    let own = kept.values.keys().filter(|(s, _)| s == section);
    own.map(|(_, key)| key.clone()).collect()
}

/// The sections that have a key, each once.
pub(super) fn sections() -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = kept().values.keys().map(|(s, _)| s.clone()).collect();
    all.dedup();
    all
}

/// Where plug-ins may keep files of their own.
pub(super) fn folder() -> Option<PathBuf> {
    let folder = FILE.as_ref()?.parent()?.to_owned();
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every byte comes back, and what another process wrote is seen.
    #[test]
    fn a_file_has_what_was_kept() {
        let mut values = BTreeMap::new();
        let all: Vec<u8> = (0..=255).collect();
        values.insert((b"Glow".to_vec(), b"Data".to_vec()), all);
        values.insert((b"Glow".to_vec(), b"Size".to_vec()), b"12".to_vec());
        values.insert((vec![0xb2, 0xe2], b"".to_vec()), Vec::new());
        assert_eq!(parse(&written(&values)).unwrap(), values);

        let folder = std::env::temp_dir().join(format!("bae-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("plug-in settings.json");
        let mut one = Kept {
            values,
            ..Kept::default()
        };
        one.save(&file).unwrap();
        let mut other = Kept::default();
        other.look(&file);
        assert_eq!(other.values, one.values);
        assert_eq!(other.read, one.read);
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn key(name: &str) -> Key {
        (b"Glow".to_vec(), name.as_bytes().to_vec())
    }

    /// What other plug-ins keep is not lost when the file cannot be read: one that is half
    /// written is kept beside the new one, one that somebody holds is left alone, and what was
    /// changed meanwhile is saved with the next change.
    #[test]
    fn a_file_that_cannot_be_read_is_not_lost() {
        let folder = std::env::temp_dir().join(format!("bae-prefs-bad-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("preferences.json");
        let half = r#"{"Other":{"Licence":"123"#;
        for n in ["preferences.bad", "preferences.2.bad"] {
            std::fs::write(&file, half).unwrap();
            let mut one = Kept::default();
            one.change(&file, key("Size"), Some(b"12".to_vec()));
            assert_eq!(std::fs::read_to_string(folder.join(n)).unwrap(), half);
            let mut other = Kept::default();
            assert_eq!(other.look(&file), Found::Fine);
            assert_eq!(other.values.get(&key("Size")), Some(&b"12".to_vec()));
        }
        // Not to be read: a folder of that name is not, for anybody.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let mut one = Kept::default();
        one.change(&file, key("Size"), Some(b"13".to_vec()));
        assert_eq!(one.values.get(&key("Size")), Some(&b"13".to_vec()));
        assert!(file.is_dir());
        // It can be read again: what others wrote is there, and what was not saved.
        std::fs::remove_dir(&file).unwrap();
        let mut other = Kept::default();
        other.change(&file, key("Color"), Some(b"red".to_vec()));
        one.change(&file, key("Mode"), Some(b"2".to_vec()));
        other.look(&file);
        for (name, value) in [("Color", "red"), ("Size", "13"), ("Mode", "2")] {
            let there = other.values.get(&key(name));
            assert_eq!(there, Some(&value.as_bytes().to_vec()), "{name}");
        }
        // Removed is removed for all.
        one.change(&file, key("Color"), None);
        other.look(&file);
        assert_eq!(other.values.get(&key("Color")), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

//! The configurations a project can name: the three of After Effects 26, which come with BAE,
//! and any `.ocio` file.
//!
//! BAE has the texts of the three, as the Academy Software Foundation and colour-science
//! publish them (`configs/`). That of ACES 1.2 goes by 91 tables of 430 MB; what they were made
//! from is computed instead ([`super::tables`]).

use std::collections::HashMap;
use std::io::Read as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use super::Config;
use crate::{ColorError, ColorSpace};

/// By the names projects of After Effects have for them.
const SHIPPED: [(&str, &[u8]); 3] = [
    (
        "ACES 1.2",
        include_bytes!(concat!(env!("OUT_DIR"), "/aces-1.2.z")),
    ),
    (
        "ACES 1.3 CG v1.0",
        include_bytes!(concat!(env!("OUT_DIR"), "/aces-1.3-cg-v1.0.z")),
    ),
    (
        "ACES 1.3 Studio v1.0",
        include_bytes!(concat!(env!("OUT_DIR"), "/aces-1.3-studio-v1.0.z")),
    ),
];

/// The names of the configurations that come with BAE; a new project's is the first.
pub fn names() -> impl Iterator<Item = &'static str> {
    SHIPPED.iter().map(|(name, _)| *name)
}

type Loaded = (Option<SystemTime>, Result<Arc<Config>, ColorError>);

/// How often a file was read: what was made of one is no longer good once this is another.
static TIMES: AtomicU64 = AtomicU64::new(0);

/// See [`TIMES`].
pub fn times_read() -> u64 {
    TIMES.load(Ordering::Relaxed)
}

static LOADED: Mutex<Option<HashMap<String, Loaded>>> = Mutex::new(None);

/// The configuration a project calls `name`: one of [`names`], or a file. A file is read again
/// once it has changed.
pub fn config(name: &str) -> Result<Arc<Config>, ColorError> {
    let shipped = SHIPPED.iter().find(|(known, _)| *known == name);
    let stamp = match shipped {
        Some(_) => None,
        None => changed(name),
    };
    let mut all = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    let all = all.get_or_insert_default();
    if let Some((_, config)) = all.get(name).filter(|(at, _)| *at == stamp) {
        return config.clone();
    }
    TIMES.fetch_add(1, Ordering::Relaxed);
    let config = match shipped {
        Some((_, packed)) => unpacked(packed),
        None => Config::load(Path::new(name)),
    };
    let config = config.map(|mut config| {
        config.id = name.to_owned();
        Arc::new(config)
    });
    all.insert(name.to_owned(), (stamp, config.clone()));
    config
}

/// When a file was changed last. (Asked for each frame: at most once a second.)
fn changed(path: &str) -> Option<SystemTime> {
    type Seen = (std::time::Instant, Option<SystemTime>);
    static SEEN: Mutex<Option<HashMap<String, Seen>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let seen = seen.get_or_insert_default();
    if let Some((at, stamp)) = seen.get(path)
        && at.elapsed().as_millis() < 1000
    {
        return *stamp;
    }
    let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    seen.insert(path.to_owned(), (std::time::Instant::now(), stamp));
    stamp
}

/// Where the configuration `name` is, for a plug-in that reads it itself: its file, or one with
/// the text of a configuration BAE has, made when it is asked for. (That of ACES 1.2 goes by
/// tables BAE does not have: After Effects' own is of more use, where it is installed.)
pub fn file_of(name: &str) -> Option<std::path::PathBuf> {
    let Some((_, packed)) = SHIPPED.iter().find(|(known, _)| *known == name) else {
        return Some(name.into());
    };
    static MADE: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let folder = std::env::temp_dir().join("BAE OpenColorIO").join(name);
    let file = folder.join("config.ocio");
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if !made.iter().any(|m| m == name) {
        let text = text_of(packed).ok()?;
        std::fs::create_dir_all(&folder).ok()?;
        std::fs::write(&file, text).ok()?;
        made.push(name.to_owned());
    }
    Some(file)
}

/// Reads the file again the next time, whether it changed or not (Reload).
pub fn forget(name: &str) {
    let mut all = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(all) = all.as_mut() {
        all.remove(name);
    }
}

/// [`Config::id_of_file`] of the configuration `name`, kept: it is asked for with each frame.
pub fn id_of_file(name: &str, chosen: &str, path: &str) -> String {
    type Ids = (u64, HashMap<[String; 3], String>);
    static IDS: Mutex<Option<Ids>> = Mutex::new(None);
    let Ok(config) = config(name) else {
        return String::new();
    };
    let mut ids = IDS.lock().unwrap_or_else(PoisonError::into_inner);
    let (times, ids) = ids.get_or_insert_default();
    if *times != times_read() || ids.len() > 10_000 {
        *times = times_read();
        ids.clear();
    }
    let asked = [name, chosen, path].map(str::to_owned);
    ids.entry(asked)
        .or_insert_with(|| config.id_of_file(chosen, path))
        .clone()
}

/// The colour space with the id [`Config::color_space`] gives one of a project's configuration.
pub fn space(id: &str) -> Option<ColorSpace> {
    let (name, space) = id.strip_prefix("ocio:")?.rsplit_once('|')?;
    config(name).ok()?.color_space(space).ok()
}

/// What an After Effects project says of how its colours are managed: the engine (1 is OCIO), and
/// the configuration it has or would have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Management(serde_json::Map<String, serde_json::Value>);

const ENGINE: &str = "colorManagementSystem";
const CONFIGURATION: &str = "ocioConfigurationFile";

impl Management {
    /// Of the JSON a project has it in; without any it is Adobe's engine.
    pub fn of(json: &str) -> Self {
        Management(serde_json::from_str(json).unwrap_or_default())
    }

    /// With OCIO, or Adobe's.
    pub fn set_ocio(&mut self, on: bool) {
        match on {
            true => self.0.insert(ENGINE.into(), 1.into()),
            false => self.0.remove(ENGINE),
        };
    }

    /// The configuration's name or file.
    pub fn set_configuration(&mut self, name: &str) {
        self.0.insert(CONFIGURATION.into(), name.into());
    }

    /// Whether OCIO manages the project's colours.
    pub fn is_ocio(&self) -> bool {
        self.0.get(ENGINE).and_then(serde_json::Value::as_u64) == Some(1)
    }

    /// One of [`names`] or a file.
    pub fn configuration(&self) -> &str {
        let name = self.0.get(CONFIGURATION).and_then(|v| v.as_str());
        name.filter(|n| !n.is_empty()).unwrap_or(SHIPPED[0].0)
    }

    /// As a project has it.
    pub fn json(&self) -> String {
        serde_json::Value::Object(self.0.clone()).to_string()
    }
}

fn text_of(packed: &[u8]) -> Result<String, ColorError> {
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(packed)
        .read_to_string(&mut text)
        .map_err(|e| ColorError::Io(e.to_string()))?;
    Ok(text)
}

fn unpacked(packed: &[u8]) -> Result<Config, ColorError> {
    Config::parse(&text_of(packed)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each is there, and what a new project of it has too.
    #[test]
    fn they_come_with_bae() {
        for (name, working, view) in [
            ("ACES 1.2", "ACES - ACEScg", "ACES/sRGB"),
            (
                "ACES 1.3 CG v1.0",
                "ACEScg",
                "sRGB - Display/ACES 1.0 - SDR Video",
            ),
            (
                "ACES 1.3 Studio v1.0",
                "ACEScg",
                "sRGB - Display/ACES 1.0 - SDR Video",
            ),
        ] {
            let config = config(name).unwrap();
            let start = config.start_working_space().unwrap();
            assert_eq!(config.space(start).unwrap().name, working, "{name}");
            let (display, shown) = config.start_view().unwrap();
            assert_eq!(format!("{display}/{shown}"), view, "{name}");
            let to = config.display_view(working, &display, &shown).unwrap();
            // Middle grey of a scene is a little brighter than half on a screen's scale.
            let grey = to.apply_f64([0.18; 3]);
            assert!((grey[0] - 0.355).abs() < 0.02, "{name}: {grey:?}");
        }
        assert!(config("/nowhere/config.ocio").is_err());
    }

    /// A plug-in that reads a configuration itself finds it, too.
    #[test]
    fn they_are_there_as_files() {
        for (name, _) in SHIPPED {
            let file = file_of(name).unwrap();
            let read = Config::load(&file).unwrap();
            let ours = config(name).unwrap();
            assert_eq!(read.colorspaces.len(), ours.colorspaces.len(), "{name}");
            assert_eq!(file_of(name).unwrap(), file);
        }
        let own = "/shows/film/config.ocio";
        assert_eq!(file_of(own), Some(own.into()));
    }
}

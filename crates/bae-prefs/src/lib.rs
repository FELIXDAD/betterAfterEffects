//! BAE preferences: AE 26's Edit > Preferences (macOS: After Effects > Settings…),
//! 16 pages.
//!
//! * [`schema`] describes every page and control: label, type, range, unit,
//!   default, the AE preferences key, enable conditions. The pages are generated
//!   from R1's AE 26 data ([`pages`], `gen/pages.py`).
//! * [`Preferences`] holds the values, keyed by the dotted schema key. Reading is
//!   lenient: a missing, mistyped or out-of-range value falls back to the default
//!   (clamped for numbers), and unknown keys (a newer BAE) are kept and written
//!   back so downgrading loses nothing.
//! * [`PrefsStore`] is the app-wide current value (an app resource): cheap
//!   snapshots, a generation counter to poll and change subscribers.
//! * With the `file` feature, [`PrefsStore::open`] reads and writes the file with
//!   `bae_platform::SettingsFile` (atomic writes, corrupt files moved aside), and
//!   [`common`] keeps what BAE, BAI and BPR have in common.
//!
//! The crate has no UI, GPU or platform dependency (without `file`), so domain
//! command crates can read preferences too.

#[cfg(feature = "file")]
pub mod common;
mod expr_themes;
pub mod i18n;
pub mod pages;
pub mod schema;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Map, Value};

pub use schema::{DefaultValue, Item, Kind, LABEL_NAMES, Opt, Os, PAGES, Page, Pref, Style, When};

/// Ten percent of free space, expressed in the whole GiB the control accepts.
pub fn automatic_disk_limit_gb(free: u64) -> u64 {
    ((free / 10) >> 30).min(1024)
}

/// File name in the config directory.
pub const FILE_NAME: &str = "preferences.json";

/// Where the user's skins are kept in the file (not a schema key).
const CUSTOM_SKINS: &str = "appearance.custom_skins";

/// Where the settings of a pack are in the file (not a schema key).
fn pack_key(pack: &str) -> String {
    format!("pack.{pack}")
}

/// Preference values.
#[derive(Debug, Clone, PartialEq)]
pub struct Preferences {
    // Machine-dependent values are stored here until explicitly overridden.
    ram_default: Value,
    disk_default: Value,
    ram_max: i64,
    values: BTreeMap<&'static str, Value>,
    /// Keys this version does not know (kept for newer versions).
    extra: Map<String, Value>,
}

impl Default for Preferences {
    fn default() -> Self {
        let values = schema::all()
            .iter()
            .filter(|p| !matches!(p.key, keys::RAM_RESERVED_GB | keys::DISK_LIMIT_GB))
            .map(|p| (p.key, default_json(p)))
            .collect();
        Self {
            values,
            extra: Map::new(),
            ram_default: default_json(schema::find(keys::RAM_RESERVED_GB).unwrap()),
            disk_default: default_json(schema::find(keys::DISK_LIMIT_GB).unwrap()),
            ram_max: 1024,
        }
    }
}

fn default_json(p: &Pref) -> Value {
    match p.default {
        DefaultValue::Bool(v) => Value::Bool(v),
        DefaultValue::Int(v) => Value::from(v),
        DefaultValue::Float(v) => Value::from(v),
        DefaultValue::Str(v) => Value::from(v),
    }
}

/// `v` as a valid value of `p`, or `None`.
fn validate(p: &Pref, v: &Value) -> Option<Value> {
    Some(match p.kind {
        Kind::Bool => Value::Bool(v.as_bool()?),
        Kind::Int { min, max } => {
            Value::from(v.as_f64()?.round().clamp(min as f64, max as f64) as i64)
        }
        Kind::Label => Value::from(v.as_i64()?.clamp(0, 16)),
        Kind::Float { min, max, .. } | Kind::Slider { min, max, .. } => {
            let f = v.as_f64().filter(|f| f.is_finite())?;
            Value::from(f.clamp(min, max))
        }
        Kind::Choice { options, .. } => {
            let s = v.as_str()?;
            Value::from(options.iter().find(|o| o.value == s)?.value)
        }
        Kind::Color => Value::from(parse_color(v.as_str()?).map(format_color)?),
        Kind::Timecode => Value::from(parse_timecode(v.as_str()?).map(|_| v.as_str())??),
        Kind::Text | Kind::Path => Value::from(v.as_str()?),
        Kind::AudioOutput => Value::from(v.as_str().filter(|id| !id.is_empty())?),
    })
}

/// Parses a timecode `h:mm:ss:ff` into its four numbers.
pub fn parse_timecode(s: &str) -> Option<[u32; 4]> {
    let mut parts = s.split(':').map(|p| p.trim().parse::<u32>().ok());
    let tc = [
        parts.next()??,
        parts.next()??,
        parts.next()??,
        parts.next()??,
    ];
    (parts.next().is_none() && tc[1] < 60 && tc[2] < 60).then_some(tc)
}

/// Parses `#rrggbb`.
pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([c(0)?, c(2)?, c(4)?])
}

/// Formats `#rrggbb`.
pub fn format_color(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

impl Preferences {
    /// Values from a JSON object (the file's `data`); anything invalid falls back
    /// to its default. Returns the keys that were replaced.
    pub fn from_json(data: &Map<String, Value>) -> (Self, Vec<String>) {
        let mut prefs = Self::default();
        if let Some(theme) = data.get(keys::EXPR_THEME) {
            prefs.set(keys::EXPR_THEME, theme.clone());
        }
        let mut fixed = Vec::new();
        for (key, value) in data {
            match schema::find(key) {
                Some(p) => match validate(p, value) {
                    Some(v) => {
                        if &v != value
                            && !(v.is_number() && value.is_number() && v.as_f64() == value.as_f64())
                        {
                            fixed.push(key.clone());
                        }
                        prefs.values.insert(p.key, v);
                    }
                    None => fixed.push(key.clone()),
                },
                None => {
                    prefs.extra.insert(key.clone(), value.clone());
                }
            }
        }
        prefs.apply_transparency_preset();
        (prefs, fixed)
    }

    /// Stored values, including unknown keys. Automatic hardware limits stay local.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut out = self.extra.clone();
        for (k, v) in &self.values {
            out.insert((*k).to_owned(), v.clone());
        }
        out
    }

    /// Raw value of `key` (`None` for an unknown key).
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key).or(match key {
            keys::RAM_RESERVED_GB => Some(&self.ram_default),
            keys::DISK_LIMIT_GB => Some(&self.disk_default),
            _ => None,
        })
    }

    /// Sets `key`; invalid values are clamped or rejected. Returns whether the
    /// value changed.
    pub fn set(&mut self, key: &str, value: impl Into<Value>) -> bool {
        let Some(p) = schema::find(key) else {
            return false;
        };
        let Some(v) = validate(p, &value.into()) else {
            return false;
        };
        let v = if key == keys::RAM_RESERVED_GB {
            Value::from(v.as_i64().unwrap().min(self.ram_max))
        } else {
            v
        };
        if self.values.get(p.key) == Some(&v) {
            if key == keys::EXPR_THEME && self.selected_expression_theme().is_some() {
                self.update_expression_palette(key);
                return true;
            }
            return false;
        }
        self.values.insert(p.key, v);
        match p.key {
            keys::TRANSPARENCY_PRESET => self.apply_transparency_preset(),
            keys::TRANSPARENCY_FIRST | keys::TRANSPARENCY_SECOND => {
                self.values
                    .insert(keys::TRANSPARENCY_PRESET, Value::from("custom"));
            }
            _ => self.update_expression_palette(key),
        }
        true
    }

    fn apply_transparency_preset(&mut self) {
        let (first, second) = match self.str(keys::TRANSPARENCY_PRESET) {
            "light" => ("#cccccc", "#ffffff"),
            "medium" => ("#808080", "#b3b3b3"),
            "dark" => ("#333333", "#666666"),
            "red" => ("#cc6666", "#ffcccc"),
            "orange" => ("#cc9966", "#ffe6cc"),
            "green" => ("#66aa66", "#cce6cc"),
            "blue" => ("#6699cc", "#cce6ff"),
            "purple" => ("#9966cc", "#e6ccff"),
            _ => return,
        };
        self.values
            .insert(keys::TRANSPARENCY_FIRST, Value::from(first));
        self.values
            .insert(keys::TRANSPARENCY_SECOND, Value::from(second));
    }

    /// Resets `key` to its default.
    pub fn reset(&mut self, key: &str) {
        if matches!(key, keys::RAM_RESERVED_GB | keys::DISK_LIMIT_GB) {
            self.values.remove(key);
        } else if let Some(p) = schema::find(key) {
            self.set(p.key, default_json(p));
        }
    }

    /// Use physical RAM for the default reserve and its editable upper bound.
    pub fn set_installed_ram(&mut self, bytes: u64) {
        let gib = (bytes.saturating_add(1 << 29) >> 30) as i64;
        self.ram_max = (gib - 2).clamp(3, 1024);
        self.ram_default = Value::from(((gib * 3 + 8) / 16).clamp(3, self.ram_max));
        if self.values.contains_key(keys::RAM_RESERVED_GB) {
            self.set(keys::RAM_RESERVED_GB, self.int(keys::RAM_RESERVED_GB));
        }
    }

    pub fn ram_reserve_max(&self) -> i64 {
        self.ram_max
    }

    /// An explicit cache budget takes priority over the measured default.
    pub fn set_cache_free_space(&mut self, free: u64) {
        self.disk_default = Value::from(automatic_disk_limit_gb(free));
    }

    pub fn explicit_disk_limit_gb(&self) -> Option<u64> {
        self.values.get(keys::DISK_LIMIT_GB).and_then(Value::as_u64)
    }

    /// RAM Reserved for Other Applications when the user set it (the
    /// default follows the memory installed).
    pub fn explicit_ram_reserved_gb(&self) -> Option<i64> {
        self.values
            .get(keys::RAM_RESERVED_GB)
            .and_then(Value::as_i64)
    }

    /// Restore factory values, keeping this machine's current measurements
    /// and the skins the user made (Appearance ▸ Skin; not settings but work).
    pub fn factory_defaults(&self) -> Self {
        let mut extra = Map::new();
        if let Some(skins) = self.extra.get(CUSTOM_SKINS) {
            extra.insert(CUSTOM_SKINS.to_owned(), skins.clone());
        }
        Self {
            ram_default: self.ram_default.clone(),
            disk_default: self.disk_default.clone(),
            ram_max: self.ram_max,
            extra,
            ..Self::default()
        }
    }

    /// Skins the user made (Appearance ▸ Skin), by id (`custom-<n>`): each
    /// the skin as a JSON object (bae-ui reads and writes it).
    pub fn custom_skins(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.extra
            .get(CUSTOM_SKINS)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(id, skin)| (id.as_str(), skin))
    }

    /// The custom skin `id`.
    pub fn custom_skin(&self, id: &str) -> Option<&Value> {
        self.extra.get(CUSTOM_SKINS)?.as_object()?.get(id)
    }

    /// Adds or replaces the custom skin `id`; returns whether it changed.
    pub fn set_custom_skin(&mut self, id: &str, skin: Value) -> bool {
        let all = self
            .extra
            .entry(CUSTOM_SKINS)
            .or_insert_with(|| Value::Object(Map::new()));
        if !all.is_object() {
            *all = Value::Object(Map::new());
        }
        let Some(all) = all.as_object_mut() else {
            return false;
        };
        if all.get(id) == Some(&skin) {
            return false;
        }
        all.insert(id.to_owned(), skin);
        true
    }

    /// Deletes the custom skin `id`; returns whether there was one.
    pub fn remove_custom_skin(&mut self, id: &str) -> bool {
        self.extra
            .get_mut(CUSTOM_SKINS)
            .and_then(Value::as_object_mut)
            .is_some_and(|all| all.remove(id).is_some())
    }

    /// What a pack keeps for itself (`pr`: BPR), by names only it knows.
    pub fn pack(&self, pack: &str) -> Option<&Map<String, Value>> {
        self.extra.get(&pack_key(pack))?.as_object()
    }

    /// Keeps something for a pack; `None`: it is as at first again, nothing is kept.
    pub fn set_pack(&mut self, pack: &str, key: &str, value: Option<Value>) {
        let all = self.extra.entry(pack_key(pack));
        let all = all.or_insert_with(|| Value::Object(Map::new()));
        if !all.is_object() {
            *all = Value::Object(Map::new());
        }
        let Some(all) = all.as_object_mut() else {
            return;
        };
        match value {
            Some(value) => _ = all.insert(key.to_owned(), value),
            None => _ = all.remove(key),
        }
    }

    pub fn bool(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn int(&self, key: &str) -> i64 {
        self.get(key).and_then(Value::as_i64).unwrap_or(0)
    }

    pub fn float(&self, key: &str) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }

    pub fn str(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }

    /// A color preference as RGB.
    pub fn color(&self, key: &str) -> [u8; 3] {
        parse_color(self.str(key)).unwrap_or([0, 0, 0])
    }

    /// Whether the control for `p` is enabled (its [`When`] condition holds).
    pub fn enabled(&self, p: &Pref) -> bool {
        p.enabled.is_none_or(|w| self.holds(&w))
    }

    /// Whether an enable condition holds.
    pub fn holds(&self, w: &When) -> bool {
        match w {
            When::On(key) => self.bool(key),
            When::Off(key) => !self.bool(key),
            When::Is(key, value) => self.str(key) == *value,
            When::All(all) => all.iter().all(|w| self.holds(w)),
        }
    }

    // ---- typed accessors for the settings features use ------------------------------

    /// Levels of Undo (not in AE 26's dialog; stored only).
    pub fn levels_of_undo(&self) -> usize {
        self.int(keys::LEVELS_OF_UNDO) as usize
    }

    /// Label color `index` (1..=16) as stored (AE's values, e.g. Red `#b53838`);
    /// index 0 (None) is not a setting and returns black.
    pub fn label_color(&self, index: usize) -> [u8; 3] {
        self.get(&format!("labels.label_color_{index}"))
            .and_then(Value::as_str)
            .and_then(parse_color)
            .unwrap_or_default()
    }

    /// Whether label color `index` is still AE's default.
    pub fn label_color_is_default(&self, index: usize) -> bool {
        let key = format!("labels.label_color_{index}");
        match schema::find(&key) {
            Some(Pref {
                default: DefaultValue::Str(d),
                ..
            }) => self.str(&key) == *d,
            _ => true,
        }
    }

    /// Label name `index` (the English default name until the user renames it).
    pub fn label_name(&self, index: usize) -> &str {
        self.str(&format!("labels.label_name_{index}"))
    }

    /// Directory owned by BAE below the selected or system cache root.
    pub fn preview_cache_dir(&self, default_root: &std::path::Path) -> std::path::PathBuf {
        self.disk_cache_root(default_root)
            .join("BAE Preview Frames")
    }

    /// What is painted in photo documents until it is saved, beside the preview's: emptying the
    /// disk cache leaves it alone.
    pub fn scratch_dir(&self, default_root: &std::path::Path) -> std::path::PathBuf {
        self.disk_cache_root(default_root).join("BAE Scratch")
    }

    fn disk_cache_root<'a>(&'a self, default_root: &'a std::path::Path) -> &'a std::path::Path {
        match self.str("disk.disk_cache_folder") {
            "" => default_root,
            chosen => std::path::Path::new(chosen),
        }
    }

    /// Auto-save interval in minutes, or `None` when auto-save is off.
    pub fn auto_save_minutes(&self) -> Option<u64> {
        self.bool(keys::AUTO_SAVE)
            .then(|| self.int(keys::AUTO_SAVE_INTERVAL).max(1) as u64)
    }
}

/// Keys features read (the schema has them all).
pub mod keys {
    pub const CACHE_FRAMES_WHEN_IDLE: &str = "previews.cache_frames_when_idle";
    pub const TRANSPARENCY_PRESET: &str = "grids_guides.transparency_grid_colors_preset";
    pub const TRANSPARENCY_FIRST: &str = "grids_guides.transparency_grid_color_1";
    pub const TRANSPARENCY_SECOND: &str = "grids_guides.transparency_grid_color_2";
    pub const PREVIEW_CACHE_MIB: &str = "memory_cpu.preview_cache_mib";
    /// BAE: the share of the system's GPU memory budget BAE may use (caches
    /// and decoders give memory back beyond it).
    pub const MAX_GPU_MEMORY_PERCENT: &str = "memory_cpu.max_gpu_memory_percent";
    pub const DISK_LIMIT_GB: &str = "disk.max_disk_cache_size_gb";
    pub const RAM_RESERVED_GB: &str = "memory_cpu.ram_reserved_for_other_apps_gb";
    pub const LEVELS_OF_UNDO: &str = "general.levels_of_undo";
    /// BAE: more folders with plug-ins and scripts, one on each line.
    pub const ADDED_FOLDERS: &str = "folders.added";
    /// Character panel menu ▸ Show Font Names in English (AE keeps it with
    /// its preferences; off: localized family names in the Chinese UI).
    pub const SHOW_ENGLISH_FONT_NAMES: &str = "type.show_english_font_names";
    /// BAE: agents may connect to the running app over MCP (the Agent
    /// Activity panel switches it; AE has no such preference).
    pub const AGENT_MCP_ENDPOINT: &str = "agent.mcp_endpoint";
    // Appearance
    /// BAE: the UI language (`system`, `zh-CN`, `en`).
    pub const LANGUAGE: &str = "appearance.language";
    pub const PATH_POINT_SIZE: &str = "appearance.path_point_and_handle_size";
    pub const COLOR_THEME: &str = "appearance.color_theme";
    /// BAE: the UI skin, a preset's id (`adobe`, `bae`, `nord`, …) or a custom
    /// skin's (`custom-<n>`, [`crate::Preferences::custom_skins`]); unknown
    /// ids draw the Adobe skin.
    pub const SKIN: &str = "appearance.skin";
    pub const LABEL_HANDLES: &str = "appearance.use_label_color_for_handles_and_paths";
    pub const MOTION_PATH_MODE: &str = "appearance.motion_path_mode";
    // Composition
    pub const CREATE_LAYERS_AT_START: &str = "composition.create_layers_at_comp_start";
    pub const DEFAULT_SPATIAL_LINEAR: &str = "composition.default_spatial_interpolation_linear";
    pub const SPLIT_LAYERS_ABOVE: &str = "composition.create_split_layers_above_original";
    pub const CENTER_SHAPE_ANCHOR: &str = "composition.center_anchor_point_new_shape";
    // Grids & Guides
    pub const GRID_COLOR: &str = "grids_guides.grid_color";
    pub const GRID_STYLE: &str = "grids_guides.grid_style";
    pub const GRID_SPACING: &str = "grids_guides.gridline_every";
    pub const GRID_SUBDIVISIONS: &str = "grids_guides.grid_subdivisions";
    pub const PROP_GRID_H: &str = "grids_guides.proportional_grid_horizontal";
    pub const PROP_GRID_V: &str = "grids_guides.proportional_grid_vertical";
    pub const GUIDE_COLOR: &str = "grids_guides.guides_color";
    pub const GUIDE_STYLE: &str = "grids_guides.guides_style";
    pub const ACTION_SAFE: &str = "grids_guides.action_safe";
    pub const TITLE_SAFE: &str = "grids_guides.title_safe";
    pub const CC_ACTION_SAFE: &str = "grids_guides.center_cut_action_safe";
    pub const CC_TITLE_SAFE: &str = "grids_guides.center_cut_title_safe";
    // Project > Auto-Save
    pub const AUTO_SAVE: &str = "project.auto_save_every_enabled";
    pub const AUTO_SAVE_INTERVAL: &str = "project.auto_save_interval_minutes";
    pub const AUTO_SAVE_MAX_VERSIONS: &str = "project.max_project_versions";
    pub const AUTO_SAVE_LOCATION: &str = "project.auto_save_location_mode";
    pub const AUTO_SAVE_FOLDER: &str = "project.auto_save_folder";
    /// [`AUTO_SAVE_LOCATION`] value for a custom folder.
    pub const CUSTOM_LOCATION: &str = "custom_location";
    /// BAE: the name collaborators see on a shared project (empty: the
    /// account name).
    pub const COLLABORATOR_NAME: &str = "project.collaborator_name";
    /// BAE: draw the others' mouse pointers on a shared project.
    pub const SHOW_POINTERS: &str = "project.show_collaborator_pointers";
    /// BAE: let the others on a shared project see this user's pointer.
    pub const SHARE_POINTER: &str = "project.share_my_pointer";
    /// BAE: Window ▸ Version History's automatic snapshots: on, every how
    /// many minutes, which to keep (`thinned` or `all`).
    pub const AUTO_SNAPSHOTS: &str = "project.auto_snapshots";
    pub const AUTO_SNAPSHOT_MINUTES: &str = "project.auto_snapshot_minutes";
    pub const KEEP_SNAPSHOTS: &str = "project.keep_snapshots";
    /// BAE: in a team project's folder, delete the logs of collaborators
    /// away this many days once another log holds everything in them
    /// (bae-sync spec 4.7); off: keep every log.
    pub const CLEAN_DEPARTED: &str = "project.clean_departed_logs";
    pub const DEPARTED_DAYS: &str = "project.departed_after_days";
    // Import
    pub const STILL_DURATION: &str = "import.still_footage_duration_timecode";
    pub const SEQUENCE_FPS: &str = "import.sequence_footage_fps";
    // Scripting & Expressions
    pub const EXPR_FONT_SIZE: &str = "scripting_expressions.expr_font_size";
    pub const EXPR_THEME: &str = "scripting_expressions.expr_theme";
}

type Subscriber = Box<dyn Fn(&Preferences) + Send + Sync>;

/// The app's current preferences (an app resource, `Arc<PrefsStore>`).
pub struct PrefsStore {
    current: RwLock<Arc<Preferences>>,
    display_preview: RwLock<Option<Arc<Preferences>>>,
    generation: AtomicU64,
    subscribers: Mutex<Vec<Subscriber>>,
    #[cfg(feature = "file")]
    file: Option<bae_platform::SettingsFile<file::PrefsData>>,
    #[cfg(feature = "file")]
    common: Option<common::Common>,
}

impl std::fmt::Debug for PrefsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrefsStore")
            .field("generation", &self.generation())
            .finish_non_exhaustive()
    }
}

impl Default for PrefsStore {
    fn default() -> Self {
        Self::new(Preferences::default())
    }
}

impl PrefsStore {
    /// A store that is not backed by a file.
    pub fn new(prefs: Preferences) -> Self {
        Self {
            current: RwLock::new(Arc::new(prefs)),
            display_preview: RwLock::default(),
            generation: AtomicU64::new(0),
            subscribers: Mutex::new(Vec::new()),
            #[cfg(feature = "file")]
            file: None,
            #[cfg(feature = "file")]
            common: None,
        }
    }

    /// The current values (a cheap snapshot).
    pub fn current(&self) -> Arc<Preferences> {
        self.current.read().unwrap().clone()
    }

    /// Visual settings for painting the next frame while the dialog is open.
    pub fn display(&self) -> Arc<Preferences> {
        self.display_preview
            .read()
            .unwrap()
            .clone()
            .unwrap_or_else(|| self.current())
    }

    pub fn preview_display(&self, preview: Option<&Preferences>) {
        *self.display_preview.write().unwrap() = preview.cloned().map(Arc::new);
    }

    /// Bumped on every change; poll it to refresh cached values.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Calls `f` with the new values after every change.
    pub fn subscribe(&self, f: impl Fn(&Preferences) + Send + Sync + 'static) {
        self.subscribers.lock().unwrap().push(Box::new(f));
    }

    /// Replaces the values (Preferences dialog OK), saves them when the store has a
    /// file, and notifies subscribers. Unchanged values do nothing.
    pub fn set(&self, prefs: Preferences) -> std::io::Result<()> {
        #[cfg(feature = "file")]
        let before = self.current();
        if self.publish(prefs) {
            self.save()?;
            #[cfg(feature = "file")]
            self.save_common(&before)?;
        }
        Ok(())
    }

    /// Update the effective limits without writing machine measurements to disk.
    pub fn update_capacity(&self, ram: Option<u64>, free: Option<u64>) {
        let mut prefs = (*self.current()).clone();
        if let Some(ram) = ram {
            prefs.set_installed_ram(ram);
        }
        if let Some(free) = free {
            prefs.set_cache_free_space(free);
        }
        self.publish(prefs);
    }

    fn publish(&self, prefs: Preferences) -> bool {
        if *self.current() == prefs {
            return false;
        }
        let prefs = Arc::new(prefs);
        *self.current.write().unwrap() = prefs.clone();
        self.generation.fetch_add(1, Ordering::AcqRel);
        for f in self.subscribers.lock().unwrap().iter() {
            f(&prefs);
        }
        true
    }

    /// Writes the current values to the file (no-op without one).
    pub fn save(&self) -> std::io::Result<()> {
        #[cfg(feature = "file")]
        if let Some(file) = &self.file {
            return file.save(&file::PrefsData(self.current().to_json()));
        }
        Ok(())
    }
}

#[cfg(feature = "file")]
pub mod file {
    //! Storage with `bae_platform::SettingsFile`.

    use super::*;
    use bae_platform::settings::LoadStatus;
    use bae_platform::{SettingsFile, VersionedSettings};

    /// The file's `data`: a flat object of dotted keys.
    #[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
    #[serde(transparent)]
    pub struct PrefsData(pub Map<String, Value>);

    impl VersionedSettings for PrefsData {
        const KIND: &'static str = "bae-preferences";
        const VERSION: u32 = 1;
    }

    impl PrefsStore {
        /// Loads `path` (defaults when missing or unreadable; a corrupt file is moved
        /// aside) and keeps it for [`PrefsStore::set`].
        pub fn open(path: impl Into<std::path::PathBuf>) -> (Self, LoadStatus) {
            let file = SettingsFile::<PrefsData>::new(path);
            let loaded = file.load();
            let (prefs, fixed) = Preferences::from_json(&loaded.value.0);
            if !fixed.is_empty() {
                tracing::warn!("preferences reset to defaults: {}", fixed.join(", "));
            }
            let mut store = Self::new(prefs);
            store.file = Some(file);
            (store, loaded.status)
        }
    }
}

#[cfg(test)]
mod tests;

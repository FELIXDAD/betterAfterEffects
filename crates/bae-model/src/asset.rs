//! Asset file references (ARCHITECTURE §16).
//!
//! An `Asset` prim records where its file is in three ways: relative to the project,
//! the original absolute path, and a fingerprint (size, modification time, optional
//! content hash). [`AssetResolver`] looks for the file in that order, then applies
//! team path mappings, then searches by name and fingerprint; anything still not
//! found is *missing* and can be relinked. Relinking one asset yields a
//! [`PathMapping`] ([`infer_mapping`]) that usually finds the others too.
//!
//! All stored paths use `/` separators; Windows drive letters stay (`Z:/footage`).

use crate::ColdSort as _;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compose::PrimView;
use crate::op::Op;
use crate::path::PrimPath;
use crate::time::{FrameRate, Time};
use crate::value::Value;

mod look;
mod places;
pub use look::FolderLook;
pub use places::{Place, keep_in, known, named, project_is_at, shown};

/// Attribute names on `Asset` prims.
pub mod attrs {
    pub const RELATIVE: &str = "file:relative";
    pub const ORIGINAL: &str = "file:original";
    pub const SIZE: &str = "file:size";
    pub const MTIME: &str = "file:mtime";
    pub const HASH: &str = "file:hash";
    /// Packaged trimmed clip: time of the footage item at the file's first frame.
    pub const TRIM_START: &str = "file:trim_start";
    /// The movie's own frame rate, where another is assumed ([`AssumedRate`]).
    pub const FRAME_RATE: &str = "file:frame_rate";
}

/// Incremented by Replace Footage, including a reload of the same path.
pub const FILE_REVISION: &str = "file:revision";
pub fn file_revision(prim: &crate::PrimView<'_>) -> i64 {
    match prim.value(FILE_REVISION) {
        Some(crate::Value::Int(n)) => *n,
        _ => 0,
    }
}

/// Where an asset's file is, and how to recognize it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetFile {
    /// Path relative to the project's base directory (`/`-separated), if it is on
    /// the same volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<String>,
    /// Absolute path when the asset was imported (`/`-separated). The project
    /// may not say it ([`known`]): then what stands for it there
    /// (`local:<key>/<name>`), on a computer that does not know it. Only the
    /// file's name in a project packed for somebody else.
    pub original: String,
    /// File size in bytes.
    pub size: u64,
    /// Modification time, milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime_ms: Option<i64>,
    /// BLAKE3 of the content, hex (optional; expensive for large media).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The file is a trimmed copy of the footage (a packaged project with video
    /// trimming, workstream 21): its first frame is this time of the footage
    /// item. Readers decode the file at `item time - trim_start`
    /// ([`AssetFile::file_time`]). `original` still names the untrimmed source
    /// for provenance, so the resolver never falls back to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_start: Option<Time>,
}

/// Whether two modification times (ms) are one: After Effects keeps them in
/// whole seconds. Unknown ones are not.
pub fn same_second(a: Option<i64>, b: Option<i64>) -> bool {
    let second = |ms: Option<i64>| ms.map(|ms| ms.div_euclid(1000));
    a.is_some() && second(a) == second(b)
}

impl AssetFile {
    /// Fingerprint a file on disk. `base_dir` is the project's base directory.
    pub fn from_path(
        file: &Path,
        base_dir: Option<&Path>,
        with_hash: bool,
    ) -> std::io::Result<Self> {
        let abs = fs::canonicalize(file)?;
        let meta = fs::metadata(&abs)?;
        let base = base_dir.and_then(|b| fs::canonicalize(b).ok());
        Ok(AssetFile {
            hash: if with_hash {
                Some(hash_file(&abs)?)
            } else {
                None
            },
            ..Self::from_metadata(&abs, base.as_deref(), &meta)
        })
    }

    /// The file `file` as the disk described it already; `file` and `base_dir`
    /// are real paths ([`fs::canonicalize`]).
    pub fn from_metadata(file: &Path, base_dir: Option<&Path>, meta: &fs::Metadata) -> Self {
        AssetFile {
            relative: base_dir.and_then(|b| relative_path(b, file)),
            original: to_slash(file),
            size: meta.len(),
            mtime_ms: mtime_ms(meta),
            hash: None,
            trim_start: None,
        }
    }

    /// Read from an `Asset` prim's attributes.
    pub fn from_prim(prim: &PrimView<'_>) -> Option<Self> {
        let s = |n| prim.value(n).and_then(Value::as_str).map(str::to_owned);
        let i = |n| match prim.value(n) {
            Some(Value::Int(v)) => Some(*v),
            _ => None,
        };
        Some(AssetFile {
            relative: s(attrs::RELATIVE),
            original: known(prim.value(attrs::ORIGINAL)?.as_str()?).into_owned(),
            size: i(attrs::SIZE).unwrap_or(0).max(0) as u64,
            mtime_ms: i(attrs::MTIME),
            hash: s(attrs::HASH),
            trim_start: prim.value(attrs::TRIM_START).and_then(Value::as_time),
        })
    }

    /// The file is one of those embedded in the project.
    pub fn is_embedded(&self) -> bool {
        self.relative
            .as_deref()
            .is_some_and(|r| r.starts_with("assets/"))
    }

    /// Ops that write this reference onto the asset prim at `path`, saying no
    /// more about this computer than the open project needs ([`known`]).
    pub fn to_ops(&self, path: &PrimPath) -> Vec<Op> {
        self.stored().to_ops_as_is(path)
    }

    /// [`AssetFile::to_ops`] for a reference that is as it is to be stored
    /// ([`AssetFile::stored_at`]).
    pub fn to_ops_as_is(&self, path: &PrimPath) -> Vec<Op> {
        let set = |attr: &str, value: Option<Value>| Op::SetValue {
            path: path.clone(),
            attr: attr.to_owned(),
            value,
        };
        vec![
            set(attrs::RELATIVE, self.relative.clone().map(Value::String)),
            set(attrs::ORIGINAL, Some(Value::String(self.original.clone()))),
            set(attrs::SIZE, Some(Value::Int(self.size as i64))),
            set(attrs::MTIME, self.mtime_ms.map(Value::Int)),
            set(attrs::HASH, self.hash.clone().map(Value::String)),
            set(attrs::TRIM_START, self.trim_start.map(Value::Time)),
        ]
    }

    /// The time in the file that is heard at footage item time `item_time`: the
    /// same time, or earlier by [`trim_start`](Self::trim_start) for a trimmed
    /// copy. (For a footage item with its interpretation: [`sound_time`],
    /// [`picture_time`].)
    pub fn file_time(&self, item_time: Time) -> Time {
        match self.trim_start {
            Some(start) => item_time - start,
            None => item_time,
        }
    }

    pub fn file_name(&self) -> &str {
        self.original.rsplit('/').next().unwrap_or(&self.original)
    }
}

/// Interpret Footage's "Assume this frame rate": the footage item shows the
/// frames one after the other at this rate, slower or faster than the file has
/// them.
///
/// As measured in AE 26.2.1 (24 fps assumed to be 12, 23.976, 48 and 60): at item
/// time `t` the frame `floor(t × rate)` is seen, and the item is as long as its
/// frames take. The sound stays as it is in the file, speed and pitch. Layers
/// keep their times and keyframes; what goes past the end of an item that got
/// shorter (an out point, where a time remap goes) counts as its end, until it is
/// longer again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssumedRate {
    file: FrameRate,
    item: FrameRate,
    /// The frames are files: they have no time but the item's.
    sequence: bool,
}

impl AssumedRate {
    /// `None`: the footage item `prim` plays as its file does.
    pub fn of(prim: &PrimView<'_>) -> Option<Self> {
        let rate = |attr| match prim.value(attr) {
            Some(Value::FrameRate(rate)) => Some(*rate),
            _ => None,
        };
        let file = rate(attrs::FRAME_RATE)?;
        let mut item = rate("frame_rate")?;
        // AE's Remove Pulldown: four frames in the time of the file's five, all
        // of which BAE shows.
        if prim.value("ae:removePulldown").is_some() {
            item = FrameRate::from_fps(item.as_f64() * 1.25);
        }
        let sequence = prim.value("kind").and_then(Value::as_str) == Some("sequence");
        (file != item).then_some(AssumedRate {
            file,
            item,
            sequence,
        })
    }

    /// The time in the file that is seen at item time `time`: of the same frame,
    /// as far into it.
    pub fn to_file(self, time: Time) -> Time {
        if self.sequence {
            return time;
        }
        Self::same_frame(time, self.item, self.file)
    }

    /// The item time at which the frame at `time` of the file is seen.
    pub fn to_item(self, time: Time) -> Time {
        Self::same_frame(time, self.file, self.item)
    }

    /// How much of the file `span` of the item shows.
    pub fn span_in_file(self, span: Time) -> Time {
        if self.sequence {
            return span;
        }
        let of = |rate: FrameRate| (i128::from(rate.num), i128::from(rate.den));
        let ((item, item_den), (file, file_den)) = (of(self.item), of(self.file));
        let (n, d) = (item * file_den, item_den * file);
        Time((i128::from(span.0) * n).div_euclid(d.max(1)) as i64)
    }

    fn same_frame(time: Time, from: FrameRate, to: FrameRate) -> Time {
        let frame = from.time_to_frame(time);
        let of = |rate: FrameRate| {
            let start = i128::from(rate.frame_to_time(frame).0);
            let end = i128::from(rate.frame_to_time(frame.saturating_add(1)).0);
            (start, (end - start).max(1))
        };
        let ((start, length), (into, room)) = (of(from), of(to));
        // (Never into the next frame.)
        let part = (i128::from(time.0) - start) * room / length;
        Time((into + part.clamp(0, room - 1)) as i64)
    }
}

/// Interpret Footage's "Loop": the footage item is its file, `count` times over.
///
/// As measured in AE 26.2.1: the item is `count` passes long, and the first frame
/// of a pass follows the last one of the pass before it, at 23.976 and 29.97 fps
/// too (a pass is whole frames of the item: with an assumed rate, at that rate).
/// The sound starts again with the picture, sample after sample, even where the
/// file has more of it than of the picture. Past the last pass its last frame
/// stays. Layers keep their times when the count changes, as with an
/// [`AssumedRate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Passes {
    count: i64,
    one: Pass,
}

/// How long one pass is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    /// Whole frames, the seams between them (which not every rate has at a
    /// whole number of [`Time`] units).
    Frames(i64, FrameRate),
    /// Sound alone.
    Sound(Time),
}

impl Passes {
    /// `None`: the footage item `item` plays once.
    pub fn of(item: &PrimView<'_>) -> Option<Self> {
        match item.value(LOOP) {
            Some(Value::Int(count)) if *count > 1 => Self::times(item, *count),
            _ => None,
        }
    }

    fn times(item: &PrimView<'_>, count: i64) -> Option<Self> {
        let duration = item.value("duration")?.as_time()?;
        let assumed = AssumedRate::of(item);
        let duration = assumed.map_or(duration, |rate| rate.to_item(duration));
        let rate = match (assumed, item.value("frame_rate")) {
            (Some(assumed), _) => Some(assumed.item),
            (None, Some(Value::FrameRate(rate))) if rate.num > 0 && rate.den > 0 => Some(*rate),
            _ => None,
        };
        let one = match rate {
            // (The nearest: what a project says of a file's length can be a
            // little off.)
            Some(rate) => {
                let half = Time(rate.frame_duration().0 / 2);
                Pass::Frames(rate.time_to_frame(duration + half), rate)
            }
            None if item.value("has_audio").and_then(Value::as_bool) == Some(true) => {
                Pass::Sound(duration)
            }
            // A still picture.
            None => return None,
        };
        let passes = Passes {
            count: count.min(MOST_PASSES),
            one,
        };
        (passes.start(1) > Time::ZERO).then_some(passes)
    }

    pub fn count(self) -> i64 {
        self.count
    }

    /// How many frames one pass has; `None` for sound alone.
    pub fn frames(self) -> Option<i64> {
        match self.one {
            Pass::Frames(frames, _) => Some(frames),
            Pass::Sound(_) => None,
        }
    }

    /// The item time at which pass `pass` starts, from 0. ([`Self::count`]: the
    /// item's end.)
    pub fn start(self, pass: i64) -> Time {
        match self.one {
            Pass::Frames(frames, rate) => rate.frame_to_time(frames.saturating_mul(pass)),
            Pass::Sound(length) => Time(length.0.saturating_mul(pass)),
        }
    }

    /// The pass that plays at item time `time`, from 0, and the time in it: the
    /// first and the last one also before and after the item.
    pub fn at(self, time: Time) -> (i64, Time) {
        if time >= self.start(self.count) {
            return (self.count - 1, self.start(1) - Time(1));
        }
        match self.one {
            Pass::Frames(frames, rate) => {
                let frame = rate.time_to_frame(time);
                let pass = frame.div_euclid(frames).max(0);
                let into = time - rate.frame_to_time(frame);
                let frame = frame - pass * frames;
                let next = rate.frame_to_time(frame + 1);
                (pass, (rate.frame_to_time(frame) + into).min(next - Time(1)))
            }
            Pass::Sound(length) => {
                let pass = time.0.div_euclid(length.0).max(0);
                (pass, time - self.start(pass))
            }
        }
    }

    /// The time in the pass that plays at item time `time`.
    fn within(item: &PrimView<'_>, time: Time) -> Time {
        Self::of(item).map_or(time, |passes| passes.at(time).1)
    }
}

/// The animations in the file of a 3D model item, as text (a JSON list of
/// name and length in seconds), written when the file is read.
pub const MODEL_CLIPS: &str = "model:clips";

/// The names and lengths (seconds) of the animations in the file of the 3D
/// model item `item`.
pub fn model_clips(item: &PrimView<'_>) -> Vec<(String, f64)> {
    let text = item.value(MODEL_CLIPS).and_then(Value::as_str);
    text.map(parse_model_clips).unwrap_or_default()
}

/// The names and lengths written in a [`MODEL_CLIPS`].
pub fn parse_model_clips(text: &str) -> Vec<(String, f64)> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Which of `clips` a layer's `model:clip` means: a name, or `#2` for the
/// second (AE keeps the number).
pub fn model_clip(clips: &[(String, f64)], chosen: &str) -> Option<usize> {
    let named = clips.iter().position(|(name, _)| name == chosen);
    named.or_else(|| {
        let number: usize = chosen.strip_prefix('#')?.parse().ok()?;
        number.checked_sub(1).filter(|i| *i < clips.len())
    })
}

/// How often a footage item plays (Interpret Footage).
pub const LOOP: &str = "loop";
/// AE's limit.
const MOST_PASSES: i64 = 9999;

/// Whether the footage item `item` can play more than once: a still picture
/// cannot.
pub fn can_loop(item: &PrimView<'_>) -> bool {
    Passes::times(item, 2).is_some()
}

/// Whether the footage item `item` is the same picture for as long as it is
/// shown. (A length it has is only that of new layers of it, a preference.)
pub fn is_still(item: &PrimView<'_>) -> bool {
    let is = |attr, what| item.value(attr).and_then(Value::as_bool) == Some(what);
    match item.value("kind").and_then(Value::as_str) {
        Some("vector" | "model" | "solid") => true,
        Some("footage") => item.value("frame_rate").is_none() && is("has_audio", false),
        _ => false,
    }
}

/// The time in the file of the footage item `item` that is seen at item time
/// `time`. Everything that shows footage asks here; for what is heard see
/// [`sound_time`].
pub fn picture_time(item: &PrimView<'_>, time: Time) -> Time {
    let time = sound_time(item, time);
    AssumedRate::of(item).map_or(time, |rate| rate.to_file(time))
}

/// The time in the file of the footage item `item` that is heard at item time
/// `time`: an assumed frame rate changes only the picture.
pub fn sound_time(item: &PrimView<'_>, time: Time) -> Time {
    let time = Passes::within(item, time);
    AssetFile::from_prim(item).map_or(time, |file| file.file_time(time))
}

/// The time in the proxy `proxy` of the item `item` that is seen at item time
/// `time`. It stands for the whole file, also where that is trimmed, and plays
/// as often as its own interpretation says, not the item's (AE 26.2.1): past its
/// end its last frame stays.
pub fn proxy_time(item: &PrimView<'_>, proxy: &PrimView<'_>, time: Time) -> Time {
    let time = AssumedRate::of(item).map_or(time, |rate| rate.to_file(time));
    Passes::within(proxy, time)
}

/// How long the footage item `item` is (its `duration` is that of the file).
pub fn item_duration(item: &PrimView<'_>) -> Option<Time> {
    if let Some(passes) = Passes::of(item) {
        return Some(passes.start(passes.count));
    }
    let duration = item.value("duration")?.as_time()?;
    Some(AssumedRate::of(item).map_or(duration, |rate| rate.to_item(duration)))
}

/// How long the footage item `item` is, if its interpretation can make it
/// shorter than what its layers show of it: an [`AssumedRate`], or a number of
/// [`Passes`] (1 too: it may have been more). They keep that for when it is
/// longer again.
pub fn interpreted_end(item: &PrimView<'_>) -> Option<Time> {
    let interpreted =
        AssumedRate::of(item).is_some() || item.value(LOOP).is_some() && can_loop(item);
    interpreted.then(|| item_duration(item))?
}

/// Replace a path prefix: `from` (as stored, `/`-separated) → `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PathMapping {
    pub from: String,
    pub to: String,
}

impl PathMapping {
    pub fn apply(&self, path: &str) -> Option<String> {
        let rest = strip_prefix_ci(path, &self.from)?;
        let mut out = self.to.trim_end_matches('/').to_owned();
        if !rest.is_empty() {
            out.push('/');
            out.push_str(rest.trim_start_matches('/'));
        }
        Some(out)
    }
}

/// How a file was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    Relative(PathBuf),
    Original(PathBuf),
    Mapped(PathBuf),
    /// Found by name and fingerprint in a search directory.
    Searched(PathBuf),
    Missing,
}

impl Resolution {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Resolution::Relative(p)
            | Resolution::Original(p)
            | Resolution::Mapped(p)
            | Resolution::Searched(p) => Some(p),
            Resolution::Missing => None,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Resolution::Missing)
    }
}

/// Folder entries a search looks at before it gives up.
const SEARCHED: usize = 20_000;

/// Finds asset files (ARCHITECTURE §16 lookup order).
#[derive(Clone, Debug, Default)]
pub struct AssetResolver {
    /// Project base directory (relative paths resolve against it).
    pub base_dir: Option<PathBuf>,
    /// Project and team path mappings, tried in order.
    pub mappings: Vec<PathMapping>,
    /// Extra directories searched by name + fingerprint (recent folders, the
    /// project directory is always searched).
    pub search_dirs: Vec<PathBuf>,
    /// Directory depth for the name search.
    pub search_depth: usize,
}

impl AssetResolver {
    pub fn new(base_dir: Option<PathBuf>, mappings: Vec<PathMapping>) -> Self {
        AssetResolver {
            base_dir,
            mappings,
            search_dirs: Vec::new(),
            search_depth: 4,
        }
    }

    pub fn resolve(&self, file: &AssetFile) -> Resolution {
        let linked = self.resolve_recorded(file);
        if !linked.is_missing() {
            return linked;
        }
        self.search(&|| false, |entry| {
            if !entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(file.file_name())
            {
                return false;
            }
            matches(&entry.path(), file, &|| false)
        })
        .map_or(Resolution::Missing, Resolution::Searched)
    }

    /// Check the recorded reference and team mappings without walking a directory.
    pub fn resolve_recorded(&self, file: &AssetFile) -> Resolution {
        if let (Some(base), Some(rel)) = (&self.base_dir, &file.relative) {
            let p = join_relative(base, rel);
            if p.is_file() {
                return Resolution::Relative(p);
            }
        }
        // A trimmed copy's `original` is the untrimmed source: its times differ,
        // so only the copy itself (relative path, or its name and size) will do.
        let original = original_path(&file.original);
        if file.trim_start.is_none() && is_absolute(&file.original) && original.is_file() {
            return Resolution::Original(original);
        }
        // A self-contained studio folder can replace a proxy with the full
        // model. Its size, timestamp and hash need not match the previous one.
        if file.trim_start.is_none() && let Some(base)=&self.base_dir
            && let Some(name)=Path::new(file.file_name()).file_name()
            && matches!(name.to_str(),Some("car_studio.glb"|"car_proxy.glb")) {
            let beside=base.join(name);
            if beside.is_file() {return Resolution::Relative(beside);}
        }
        for m in self.mappings.iter().filter(|_| file.trim_start.is_none()) {
            if let Some(mapped) = m.apply(&file.original) {
                let p = PathBuf::from(from_slash(&mapped));
                if p.is_file() {
                    return Resolution::Mapped(p);
                }
            }
        }
        Resolution::Missing
    }

    /// Which otherwise unlinked items the ordinary name/fingerprint search
    /// already resolves. Walk the same bounded directories once for the batch.
    pub fn search_many<'a>(
        &self,
        files: impl Iterator<Item = (&'a PrimPath, &'a AssetFile)>,
        cancelled: impl Fn() -> bool,
    ) -> HashSet<PrimPath> {
        let mut names = HashMap::<String, Vec<_>>::new();
        for (item, file) in files {
            names
                .entry(file.file_name().to_ascii_lowercase())
                .or_default()
                .push((item, file));
        }
        let mut found = HashSet::new();
        if !names.is_empty() {
            self.search(&cancelled, |entry| {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if let Some(items) = names.get_mut(&name) {
                    items.retain(|(item, file)| {
                        if !matches(&entry.path(), file, &cancelled) {
                            return true;
                        }
                        found.insert((*item).clone());
                        false
                    });
                    if items.is_empty() {
                        names.remove(&name);
                    }
                }
                names.is_empty()
            });
        }
        found
    }

    /// The files under `dir` with the name and the fingerprint of each of
    /// `files`, as far as [`AssetResolver::search_many`] looks.
    pub fn search_under<'a>(
        &self,
        dir: &Path,
        files: impl Iterator<Item = (&'a PrimPath, &'a AssetFile)>,
        cancelled: impl Fn() -> bool,
    ) -> HashMap<PrimPath, Vec<PathBuf>> {
        let mut names = HashMap::<String, Vec<_>>::new();
        for (item, file) in files {
            names
                .entry(file.file_name().to_ascii_lowercase())
                .or_default()
                .push((item, file));
        }
        let mut found = HashMap::<PrimPath, Vec<PathBuf>>::new();
        if names.is_empty() {
            return found;
        }
        let (mut budget, depth) = (SEARCHED, self.search_depth);
        search(dir, depth, &mut budget, &cancelled, &mut |entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            for (item, file) in names.get(&name).into_iter().flatten() {
                if matches(&entry.path(), file, &cancelled) {
                    let paths = found.entry((*item).clone()).or_default();
                    paths.push(entry.path());
                }
            }
            false
        });
        found
    }

    fn search(
        &self,
        cancelled: &impl Fn() -> bool,
        mut visit: impl FnMut(&fs::DirEntry) -> bool,
    ) -> Option<PathBuf> {
        let mut budget = SEARCHED;
        self.base_dir
            .iter()
            .chain(&self.search_dirs)
            .find_map(|dir| search(dir, self.search_depth, &mut budget, cancelled, &mut visit))
    }
}

/// The mapping implied by relinking `original` (as stored) to `found`: the longest
/// common tail of path segments is kept, the differing heads become the mapping.
/// `None` if only the file name matches nothing or the paths are identical.
pub fn infer_mapping(original: &str, found: &Path) -> Option<PathMapping> {
    let found = to_slash(found);
    let a: Vec<&str> = original.split('/').collect();
    let b: Vec<&str> = found.split('/').collect();
    let common = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count();
    if common == 0 || common == a.len().min(b.len()) && a.len() == b.len() {
        return None;
    }
    let from = a[..a.len() - common].join("/") + "/";
    let to = b[..b.len() - common].join("/") + "/";
    Some(PathMapping { from, to })
}

fn search(
    dir: &Path,
    depth: usize,
    budget: &mut usize,
    cancelled: &impl Fn() -> bool,
    visit: &mut impl FnMut(&fs::DirEntry) -> bool,
) -> Option<PathBuf> {
    if *budget == 0 || cancelled() {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if *budget == 0 || cancelled() {
            return None;
        }
        *budget -= 1;
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            subdirs.push(path);
        } else if visit(&entry) {
            return Some(path);
        }
    }
    if depth == 0 {
        return None;
    }
    subdirs.cold_sort();
    subdirs
        .into_iter()
        .find_map(|d| search(&d, depth - 1, budget, cancelled, visit))
}

/// Fingerprint check: size must match; the hash too when recorded.
fn matches(path: &Path, file: &AssetFile, cancelled: &impl Fn() -> bool) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != file.size {
        return false;
    }
    match &file.hash {
        Some(h) => hash_file_cancellable(path, cancelled).is_ok_and(|x| &x == h),
        None => true,
    }
}

fn mtime_ms(meta: &fs::Metadata) -> Option<i64> {
    let d = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(d.as_millis()).ok()
}

/// Whether `path`, as stored (of whatever system), says where a file is: a
/// packed project only keeps names ([`AssetFile::original`]), which are not
/// to be looked for in whatever folder the program happens to run in.
pub fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    drive || path.starts_with('/') || path.starts_with(r"\\")
}

/// The last part of `path`, as stored on whatever system.
pub fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// BLAKE3 of a file, hex.
pub fn hash_file(path: &Path) -> std::io::Result<String> {
    hash_file_cancellable(path, || false)
}

/// Read large media in chunks so cancelling a locate can stop network I/O.
pub fn hash_file_cancellable(path: &Path, cancelled: impl Fn() -> bool) -> std::io::Result<String> {
    use std::io::{BufRead, BufReader, ErrorKind};
    let mut hasher = blake3::Hasher::new();
    let mut reader = BufReader::with_capacity(64 * 1024, fs::File::open(path)?);
    loop {
        if cancelled() {
            return Err(ErrorKind::Interrupted.into());
        }
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        hasher.update(chunk);
        let n = chunk.len();
        reader.consume(n);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// A path as stored: `/`-separated. Windows' extended-length prefix is
/// dropped: `\\?\C:\a` is `C:/a`, and a network share's `\\?\UNC\server\share\a`
/// (what `canonicalize` gives for shares and mapped drives) is
/// `//server/share/a` (#868).
pub fn to_slash(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(share) = s.strip_prefix(r"\\?\UNC\") {
        return format!("//{}", share.replace('\\', "/"));
    }
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.replace('\\', "/")
}

/// The stored `original` path as a path of this system. Projects saved before
/// #868 stored a share as `UNC/server/share/a`; on Windows that is the share.
fn original_path(s: &str) -> PathBuf {
    match s.strip_prefix("UNC/") {
        Some(share) if cfg!(windows) => PathBuf::from(from_slash(&format!("//{share}"))),
        _ => PathBuf::from(from_slash(s)),
    }
}

fn from_slash(s: &str) -> String {
    if cfg!(windows) {
        s.replace('/', "\\")
    } else {
        s.to_owned()
    }
}

/// `relative` (`/`-separated) from the project's base ([`crate::project::base_dir`]).
/// `..` is taken off by name: the base may be the project file itself, which
/// no file system looks into.
pub fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_owned();
    let relative = PathBuf::from(from_slash(relative));
    for part in relative.components() {
        match part {
            std::path::Component::ParentDir
                if !matches!(
                    path.components().next_back(),
                    None | Some(std::path::Component::ParentDir)
                ) =>
            {
                path.pop();
            }
            std::path::Component::CurDir => {}
            part => path.push(part),
        }
    }
    path
}

fn relative_path(base: &Path, path: &Path) -> Option<String> {
    let base: Vec<_> = base.components().collect();
    let path_c: Vec<_> = path.components().collect();
    // Different roots (other drive / volume): no relative path.
    if base.first() != path_c.first() {
        return None;
    }
    let common = base.iter().zip(&path_c).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> =
        std::iter::repeat_n("..".to_owned(), base.len() - common).collect();
    parts.extend(
        path_c[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    Some(parts.join("/"))
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix = prefix.trim_end_matches('/');
    if !s.get(..prefix.len())?.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = &s[prefix.len()..];
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// The first and the last frame number the numbered image sequence `item` is
/// made of: what was there when it was imported or AE saved it, whatever files
/// are in its folder now. `None`: no such sequence, or not known.
pub fn sequence_range(item: &PrimView<'_>) -> Option<(i64, i64)> {
    if item.value("kind")?.as_str()? != "sequence"
        || item.value("sequence:pattern")?.as_str()?.starts_with("*.")
    {
        return None;
    }
    let Value::Int(first) = item.value("sequence:first_frame")? else {
        return None;
    };
    // (The item's length is that of the file, at the file's own rate.)
    let rate = item.value(attrs::FRAME_RATE);
    let Value::FrameRate(rate) = rate.or_else(|| item.value("frame_rate"))? else {
        return None;
    };
    let length = item.value("duration")?.as_time()?;
    let count = (length.as_seconds() * rate.as_f64()).round() as i64;
    (count > 0).then(|| (*first, first.saturating_add(count - 1)))
}

/// AE's name for a numbered sequence: its frames in brackets (`shot_####.png`,
/// 1 to 24: `shot_[0001-0024].png`), those of a part of one in braces.
pub fn sequence_name(pattern: &str, (first, last): (i64, i64), part: bool) -> String {
    let Some(start) = pattern.find('#') else {
        return pattern.to_owned();
    };
    let width = pattern[start..].chars().take_while(|c| *c == '#').count();
    let [open, close] = if part { ["{", "}"] } else { ["[", "]"] };
    format!(
        "{}{open}{first:0width$}-{last:0width$}{close}{}",
        &pattern[..start],
        &pattern[start + width..],
    )
}

/// Whether the sequence `item` has the name it came with: read again, it is
/// named after the frames it then has (AE).
pub fn has_sequence_name(item: &PrimView<'_>, name: &str) -> bool {
    let Some(range) = sequence_range(item) else {
        return false;
    };
    let pattern = item.value("sequence:pattern").and_then(Value::as_str);
    let own = pattern.map(|p| sequence_name(p, range, sequence_part(item).is_some()));
    let file = AssetFile::from_prim(item).map(|f| f.original);
    let file = file.as_deref().and_then(|f| f.rsplit(['/', '\\']).next());
    own.as_deref() == Some(name) || file == Some(name)
}

/// [`sequence_range`] when only that part of the sequence was asked for: its
/// files read again are that part, not what else is there.
pub fn sequence_part(item: &PrimView<'_>) -> Option<(i64, i64)> {
    let part = item.value("sequence:part")?.as_bool()?;
    part.then(|| sequence_range(item)).flatten()
}

/// Files in the selected image's directory with the same extension, in filename order.
pub fn alphabetical_frames(file: &Path) -> std::io::Result<Vec<PathBuf>> {
    let dir = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .extension()
            .zip(file.extension())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            && !path
                .file_name()
                .is_some_and(|s| s.to_string_lossy().starts_with('.'))
            && path.is_file()
        {
            paths.push(path);
        }
    }
    paths.cold_sort();
    Ok(paths)
}

/// AE proxies (File ▸ Set Proxy): the stand-in file of a footage item or comp
/// is an `Asset` prim with this name under the item.
pub const PROXY_PRIM: &str = "proxy";
/// Item attribute: its proxy is used where proxies are on.
pub const PROXY_ENABLED: &str = "proxy:enabled";

/// The proxy prim of `item`, if it has one.
pub fn proxy_of(stage: &crate::Stage, item: &PrimPath) -> Option<PrimPath> {
    let path = item.child(PROXY_PRIM).ok()?;
    stage
        .prim(&path)
        .is_some_and(|v| v.is_a(&crate::PrimType::ASSET))
        .then_some(path)
}

/// The proxy of `item` when it has one and it is on.
pub fn proxy_in_use(stage: &crate::Stage, item: &PrimPath) -> Option<PrimPath> {
    let on = stage
        .prim(item)
        .and_then(|v| v.value(PROXY_ENABLED).and_then(crate::Value::as_bool))
        == Some(true);
    on.then(|| proxy_of(stage, item)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #868: a share (or a mapped drive, which `canonicalize` turns into its
    /// share) stays an absolute `//server/share/...` path; local drives lose
    /// only the extended-length prefix.
    #[test]
    fn windows_shares_stay_absolute() {
        let share = Path::new(r"\\?\UNC\nas\footage\shots\red.png");
        assert_eq!(to_slash(share), "//nas/footage/shots/red.png");
        assert_eq!(to_slash(Path::new(r"\\?\C:\proj\a.mov")), "C:/proj/a.mov");
        assert_eq!(
            to_slash(Path::new(r"\\nas\footage\a.mov")),
            "//nas/footage/a.mov"
        );
        assert_eq!(
            to_slash(Path::new("/Volumes/footage/a.mov")),
            "/Volumes/footage/a.mov"
        );
        // Stored before the fix.
        let legacy = original_path("UNC/nas/footage/red.png");
        if cfg!(windows) {
            assert_eq!(legacy, PathBuf::from(r"\\nas\footage\red.png"));
        } else {
            assert_eq!(legacy, PathBuf::from("UNC/nas/footage/red.png"));
        }
    }

    /// The frames and lengths AE 26.2.1 gave a movie of 24 fps and 96 frames in
    /// a comp of 48 fps.
    #[test]
    fn an_assumed_frame_rate_shows_the_frames_ae_does() {
        let rate = |fps| AssumedRate {
            file: FrameRate::FPS_24,
            item: FrameRate::from_fps(fps),
            sequence: false,
        };
        let four = FrameRate::FPS_24.frame_to_time(96);
        for (fps, frames, length) in [
            (12.0, [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3], 8.0),
            (23.976, [0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5], 4.004),
            (48.0, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], 2.0),
            (60.0, [0, 1, 2, 3, 5, 6, 7, 8, 10, 11, 12, 13, 15], 1.6),
        ] {
            let rate = rate(fps);
            let at = |n: usize| rate.to_file(FrameRate::new(48, 1).frame_to_time(n as i64));
            let shown: Vec<i64> = (0..13)
                .map(|n| FrameRate::FPS_24.time_to_frame(at(n)))
                .collect();
            assert_eq!(shown, frames, "{fps}");
            assert_eq!(rate.to_item(four), Time::from_seconds(length), "{fps}");
        }
    }

    /// Each frame of the item is one of the file, whatever the rates: also where
    /// neither has whole flicks.
    #[test]
    fn an_assumed_frame_rate_goes_there_and_back() {
        let rates = [
            11.987, 12.0, 23.976, 24.0, 25.0, 29.97, 47.5, 59.94, 60.0, 119.88, 999.0,
        ];
        for file in rates.map(FrameRate::from_fps) {
            for item in rates.map(FrameRate::from_fps) {
                let rate = AssumedRate {
                    file,
                    item,
                    sequence: false,
                };
                for n in (-3..50).chain([999, 86_400, 1_234_567]) {
                    let (start, next) = (item.frame_to_time(n), item.frame_to_time(n + 1));
                    let into = start + Time((next - start).0 * 3 / 4);
                    for t in [start, into, next - Time(1)] {
                        let there = rate.to_file(t);
                        assert_eq!(file.time_to_frame(there), n, "{file} {item} {t:?}");
                        assert_eq!(item.time_to_frame(rate.to_item(there)), n);
                    }
                }
                let second = Time(Time::FLICKS_PER_SECOND);
                let ratio = rate.span_in_file(second).as_seconds();
                assert!((ratio - item.as_f64() / file.as_f64()).abs() < 1e-6);
            }
        }
    }

    /// The frames AE 26.2.1 shows of 8 that play 5 times: each pass starts with
    /// the first one, whatever the rate, and the last one stays at the end.
    #[test]
    fn footage_that_loops_shows_each_pass_whole() {
        let rates = [10.0, 11.987, 23.976, 24.0, 29.97, 47.5, 59.94, 999.0];
        for rate in rates.map(FrameRate::from_fps) {
            let passes = Passes {
                count: 5,
                one: Pass::Frames(8, rate),
            };
            assert_eq!(passes.start(5), rate.frame_to_time(40), "{rate}");
            for frame in -3_i64..60 {
                let (start, next) = (rate.frame_to_time(frame), rate.frame_to_time(frame + 1));
                let (pass, shown) = match frame {
                    ..0 => (0, frame),
                    0..40 => (frame / 8, frame % 8),
                    _ => (4, 7),
                };
                for time in [start, start + Time((next - start).0 / 2), next - Time(1)] {
                    let (at, within) = passes.at(time);
                    assert_eq!(
                        (at, rate.time_to_frame(within)),
                        (pass, shown),
                        "{rate} {frame}"
                    );
                }
            }
        }
        // A second of sound, three times.
        let second = Time::from_seconds(1.0);
        let passes = Passes {
            count: 3,
            one: Pass::Sound(second),
        };
        let at = |t: f64| passes.at(Time::from_seconds(t));
        assert_eq!(at(0.5), (0, Time::from_seconds(0.5)));
        assert_eq!(at(1.0), (1, Time::ZERO));
        assert_eq!(at(2.75), (2, Time::from_seconds(0.75)));
        assert_eq!(at(3.0), (2, second - Time(1)));
        assert_eq!(passes.start(3), Time::from_seconds(3.0));
    }

    #[test]
    fn mapping_apply_and_infer() {
        let m = PathMapping {
            from: "Z:/".into(),
            to: "/Volumes/NAS/".into(),
        };
        assert_eq!(m.apply("Z:/proj/a.mov").unwrap(), "/Volumes/NAS/proj/a.mov");
        assert_eq!(m.apply("z:/proj").unwrap(), "/Volumes/NAS/proj");
        assert_eq!(m.apply("Y:/proj"), None);
        let inferred = infer_mapping(
            "Z:/proj/footage/a.mov",
            Path::new("/Volumes/NAS/proj/footage/a.mov"),
        )
        .unwrap();
        assert_eq!(inferred.from, "Z:/");
        assert_eq!(inferred.to, "/Volumes/NAS/");
        assert_eq!(
            inferred.apply("Z:/proj/footage/b.mov").unwrap(),
            "/Volumes/NAS/proj/footage/b.mov"
        );
        assert_eq!(infer_mapping("/a/b.mov", Path::new("/a/b.mov")), None);
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path(Path::new("/p/film.bae"), Path::new("/p/footage/a.mov")).unwrap(),
            "../footage/a.mov"
        );
        assert_eq!(
            relative_path(Path::new("/p"), Path::new("/p/a.mov")).unwrap(),
            "a.mov"
        );
    }
}

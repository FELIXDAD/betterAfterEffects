//! What the columns and the search say of an item.

use bae_model::{AssetFile, PrimPath, Stage, Time, Value, asset};
use bae_ui::{tr, widgets};

use super::side::{Facts, Kind, Kinds, kind_of};

/// A footage file's size, read once per path (the list redraws every frame).
fn file_size(path: &str) -> Option<u64> {
    thread_local! {
        static SIZES: std::cell::RefCell<std::collections::HashMap<String, Option<u64>>> =
            std::cell::RefCell::default();
    }
    SIZES.with(|m| {
        *m.borrow_mut()
            .entry(path.to_owned())
            .or_insert_with(|| std::fs::metadata(path).ok().map(|m| m.len()))
    })
}

/// "834 KB", "2.3 MB" (AE's Size column).
pub fn format_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    let b = n as f64;
    if b < KB {
        format!("{n} bytes")
    } else if b < KB * KB {
        format!("{:.0} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

/// The Type column's text for footage (English, for `tr`).
pub fn footage_type(stage: &Stage, path: &PrimPath, kind: &Kind) -> &'static str {
    match kind {
        Kind::Solid => "Solid",
        Kind::Subclip => "Subclip",
        _ => {
            let kind = stage.prim(path);
            let kind = kind.and_then(|v| v.static_value("kind"));
            match kind {
                Some(Value::Enum(k)) if k == "placeholder" => "Placeholder",
                _ => "Footage",
            }
        }
    }
}

/// What `path` says of itself, whatever it is.
pub(super) fn facts(stage: &Stage, path: &PrimPath, kind: &Kind, kinds: &Kinds) -> Facts {
    if let Kind::Of(of) = kind {
        return kinds
            .get(of)
            .map_or_else(Facts::default, |k| k.facts(stage, path));
    }
    let Some(v) = stage.prim(path).filter(|_| *kind != Kind::Folder) else {
        return Facts::default();
    };
    let value = |key: &str| v.static_value(key);
    let time = |key: &str| match value(key) {
        Some(Value::Time(t)) => Some(t),
        _ => None,
    };
    // A part is like all of it, only not as long.
    if *kind == Kind::Subclip
        && let Some(whole) = value("subclip:of").and_then(|v| v.as_prim_ref().cloned())
        && let Some(of) = kind_of(stage, &whole, &|t| kinds.has(t)).filter(|k| k != kind)
    {
        let all = facts(stage, &whole, &of, kinds);
        let from = time("subclip:in").unwrap_or_default();
        let to = time("subclip:out").or(all.duration).unwrap_or(from);
        return Facts {
            start: Some(all.start.unwrap_or_default() + from),
            duration: Some(to - from),
            ..all
        };
    }
    let number = |key: &str| value(key).and_then(|v| v.as_f64());
    let rate = match value("frame_rate") {
        Some(Value::FrameRate(rate)) => Some(rate),
        Some(n) => (n.as_f64())
            .filter(|fps| *fps > 0.0)
            .map(bae_model::FrameRate::from_fps),
        None => None,
    };
    Facts {
        size: number("width").zip(number("height")).map(|(w, h)| [w, h]),
        rate,
        start: time("media_start"),
        duration: asset::item_duration(&v),
        used: None,
    }
}

/// One item with what its columns say.
pub(super) struct Cells<'a> {
    pub stage: &'a Stage,
    pub path: &'a PrimPath,
    pub kind: &'a Kind,
    pub kinds: &'a Kinds,
    pub facts: Facts,
}

impl Cells<'_> {
    fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Folder => "Folder",
            Kind::Of(of) => self.kinds.get(of).map_or("", |k| k.type_name()),
            footage => footage_type(self.stage, self.path, footage),
        }
    }

    fn file(&self) -> Option<AssetFile> {
        AssetFile::from_prim(&self.stage.prim(self.path)?)
    }

    fn bytes(&self) -> Option<u64> {
        // AE's Size is the file's size (empty for comps, solids, folders).
        (*self.kind == Kind::Footage)
            .then(|| self.file())
            .flatten()
            .and_then(|f| file_size(&f.original))
    }

    /// The times of the columns that have one.
    fn time(&self, title: &str) -> Option<Time> {
        let Facts {
            rate,
            duration,
            used,
            ..
        } = self.facts;
        let start = self.facts.start.unwrap_or(Time::ZERO);
        let own = |key: &str| {
            let v = self.stage.prim(self.path)?;
            match v.static_value(key) {
                Some(Value::Time(t)) => Some(t),
                _ => None,
            }
        };
        let end =
            (duration.zip(rate)).map(|(d, r)| start + (d - r.frame_to_time(1)).max(Time::ZERO));
        match title {
            "Media Start" => duration.map(|_| start),
            "In Point" | "Video In Point" => (used.map(|(a, _)| a))
                .or_else(|| own("in_point"))
                .or(duration.map(|_| start)),
            "Media End" => end,
            "Out Point" | "Video Out Point" => {
                (used.map(|(_, b)| b)).or_else(|| own("out_point")).or(end)
            }
            "Duration" | "Media Duration" | "Video Duration" => duration,
            _ => None,
        }
    }

    pub fn text(&self, title: &str) -> String {
        let text = |key: &str| {
            (self.stage.prim(self.path))
                .and_then(|v| v.static_value(key))
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default()
        };
        let size = || {
            let size = self.facts.size.filter(|_| *self.kind != Kind::Folder);
            size.map_or_else(String::new, |[w, h]| format!("{w} × {h}"))
        };
        match title {
            "Type" => tr(self.type_name()).to_owned(),
            "Size" => self.bytes().map(format_bytes).unwrap_or_default(),
            // "30", "29.97" (AE drops trailing zeros).
            "Frame Rate" => (self.facts.rate)
                .map(|r| {
                    format!("{:.2}", r.as_f64())
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned()
                })
                .unwrap_or_default(),
            "File Path" => (self.file())
                .map(|f| asset::shown(&f.original).into_owned())
                .unwrap_or_default(),
            "Tape Name" => text("tape_name"),
            "Comment" => text("comment"),
            "Date" => (self.file())
                .and_then(|f| f.mtime_ms)
                .and_then(|ms| {
                    let duration = std::time::Duration::from_millis(ms.unsigned_abs());
                    if ms < 0 {
                        std::time::UNIX_EPOCH.checked_sub(duration)
                    } else {
                        std::time::UNIX_EPOCH.checked_add(duration)
                    }
                })
                .map(crate::dates::moment)
                .unwrap_or_default(),
            "Video Info" => match (size(), self.facts.rate) {
                (size, Some(r)) if !size.is_empty() => format!("{size} ({:.2} fps)", r.as_f64()),
                (size, _) => size,
            },
            title => (self.time(title).zip(self.facts.rate))
                .map(|(t, r)| widgets::timecode(r.time_to_frame(t), r.as_f64()))
                .unwrap_or_default(),
        }
    }

    /// What the items go by when they are sorted by this column.
    pub fn order(&self, title: &str) -> Order {
        let number = match title {
            "Label" => {
                let v = self.stage.prim(self.path);
                v.and_then(|v| v.static_value("label")?.as_f64())
            }
            "Size" => self.bytes().map(|n| n as f64),
            "Frame Rate" => self.facts.rate.map(|r| r.as_f64()),
            "Date" => (self.file()).and_then(|f| f.mtime_ms).map(|ms| ms as f64),
            title => self.time(title).map(|t| t.as_seconds()),
        };
        let words = match title {
            "Name" => super::name_of(self.stage, self.path).to_lowercase(),
            _ if number.is_some() => String::new(),
            title => self.text(title).to_lowercase(),
        };
        Order(number.unwrap_or(f64::NEG_INFINITY), words)
    }
}

/// By number, then by text; what has neither comes first.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Order(f64, String);

impl Order {
    pub fn compare(&self, other: &Self) -> std::cmp::Ordering {
        (self.0.total_cmp(&other.0)).then_with(|| self.1.cmp(&other.1))
    }
}

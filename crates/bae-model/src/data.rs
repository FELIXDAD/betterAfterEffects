//! Data footage (AE's data-driven animation): JSON, CSV, TSV and mgJSON files
//! imported as footage items. The item keeps the file's text (`data:source`,
//! its format in `data:format`); this module parses it once (shared through
//! [`parsed`]) and answers what expressions and data layers ask:
//!
//! * [`DataSource::outline`]: the tree a data layer shows in its Data group
//!   (AE 26.2.1: JSON arrays as "dataOutline 0" …, object keys by name, array
//!   members "Color 0" …; CSV / TSV one group per column with "<Header> <row>";
//!   mgJSON its `dataOutline` by `displayName`);
//! * [`DataSource::value`] = `footage(…).dataValue(path)` (CSV / TSV paths are
//!   `[column, row]` without the header row, checked in AE);
//! * [`DataSource::key_times`] / [`DataSource::key_values`] =
//!   `dataKeyTimes` / `dataKeyValues` of mgJSON dynamic streams (seconds from
//!   the first sample of the file; numbers interpolate linearly).
//!
//! JSON is read with its keys in file order (AE indexes object members by
//! position), so this has its own small JSON reader.

use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;

/// Asset attribute: the data file's text.
pub const SOURCE: &str = "data:source";
/// Asset attribute: `json`, `csv`, `tsv` or `mgjson`.
pub const FORMAT: &str = "data:format";

/// The kinds of data file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataFormat {
    Json,
    Csv,
    Tsv,
    Mgjson,
}

impl DataFormat {
    /// From a file extension (`json`, `csv`, `tsv`, `mgjson`), any case.
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "json" => Self::Json,
            "csv" => Self::Csv,
            "tsv" => Self::Tsv,
            "mgjson" => Self::Mgjson,
            _ => return None,
        })
    }

    /// The `data:format` token.
    pub fn token(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Mgjson => "mgjson",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::from_extension(token)
    }
}

/// A JSON value with object members in file order.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Number(n) => Some(*n),
            Json::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    /// Child `i` of an array, or the `i`-th member of an object.
    fn child(&self, i: usize) -> Option<&Json> {
        match self {
            Json::Array(a) => a.get(i),
            Json::Object(m) => m.get(i).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Parses JSON text (RFC 8259; AE rejects anything else at import).
pub fn parse_json(text: &str) -> Result<Json, String> {
    let mut p = JsonParser {
        s: text.as_bytes(),
        i: 0,
    };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("unexpected text at byte {}", p.i));
    }
    Ok(v)
}

struct JsonParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl JsonParser<'_> {
    fn ws(&mut self) {
        while self
            .s
            .get(self.i)
            .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.i += 1;
        }
        // A UTF-8 byte order mark at the start.
        if self.i == 0 && self.s.starts_with(b"\xEF\xBB\xBF") {
            self.i = 3;
            self.ws();
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 256 {
            return self.err("too deeply nested");
        }
        match self.s.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut members = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Object(members));
                }
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return self.err("expected ':'");
                    }
                    self.i += 1;
                    self.ws();
                    let v = self.value(depth + 1)?;
                    members.push((key, v));
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Object(members));
                        }
                        _ => return self.err("expected ',' or '}'"),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    self.ws();
                    items.push(self.value(depth + 1)?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return self.err("expected ',' or ']'"),
                    }
                }
            }
            Some(b'"') => self.string().map(Json::String),
            Some(b't') if self.s[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f') if self.s[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(Json::Bool(false))
            }
            Some(b'n') if self.s[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(Json::Null)
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let start = self.i;
                self.i += 1;
                while self.s.get(self.i).is_some_and(|c| {
                    c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-')
                }) {
                    self.i += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                text.parse::<f64>()
                    .map(Json::Number)
                    .or_else(|_| self.err("bad number"))
            }
            _ => self.err("unexpected character"),
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.s.get(self.i) != Some(&b'"') {
            return self.err("expected a string");
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return self.err("unterminated string");
            };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else {
                        return self.err("unterminated string");
                    };
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hex = |p: &mut Self| -> Result<u32, String> {
                                let h =
                                    p.s.get(p.i..p.i + 4)
                                        .and_then(|h| std::str::from_utf8(h).ok())
                                        .and_then(|h| u32::from_str_radix(h, 16).ok());
                                p.i += 4;
                                h.ok_or_else(|| format!("bad \\u escape at byte {}", p.i))
                            };
                            let mut code = hex(self)?;
                            if (0xD800..0xDC00).contains(&code)
                                && self.s.get(self.i..self.i + 2) == Some(b"\\u")
                            {
                                self.i += 2;
                                let low = hex(self)?;
                                code = 0x10000
                                    + ((code - 0xD800) << 10)
                                    + (low.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(code).unwrap_or('\u{FFFD}')
                        }
                        _ => return self.err("bad escape"),
                    };
                    let mut buf = [0; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| "invalid UTF-8".to_owned())
    }
}

/// A value a data stream holds.
#[derive(Clone, Debug, PartialEq)]
pub enum DataValue {
    Number(f64),
    String(String),
    Array(Vec<f64>),
}

/// One row of a data layer's Data group.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineNode {
    /// The name the Timeline shows.
    pub name: String,
    /// `dataValue` path.
    pub path: Vec<usize>,
    pub kind: NodeKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Group(Vec<OutlineNode>),
    /// A value that does not change; numbers or text.
    Static {
        text: bool,
    },
    /// An mgJSON stream; `decimals`: the digits AE shows (its expression
    /// ends in `.toFixed(n)`).
    Dynamic {
        text: bool,
        decimals: Option<u32>,
    },
}

#[derive(Clone, Debug)]
struct Stream {
    /// Seconds from the file's first sample.
    times: Vec<f64>,
    values: Vec<DataValue>,
    linear: bool,
}

/// A parsed data file.
#[derive(Clone, Debug)]
pub struct DataSource {
    pub format: DataFormat,
    json: Json,
    /// CSV / TSV: header, then rows.
    table: Vec<Vec<String>>,
    /// mgJSON streams by `sampleSetID`.
    streams: FxHashMap<String, Stream>,
    duration: Option<f64>,
}

impl DataSource {
    /// Parses `text` as `format`; the error says why AE would refuse it.
    pub fn parse(format: DataFormat, text: &str) -> Result<Self, String> {
        let mut out = DataSource {
            format,
            json: Json::Null,
            table: Vec::new(),
            streams: FxHashMap::default(),
            duration: None,
        };
        match format {
            DataFormat::Json => out.json = parse_json(text)?,
            DataFormat::Csv => out.table = parse_table(text, b','),
            DataFormat::Tsv => out.table = parse_table(text, b'\t'),
            DataFormat::Mgjson => {
                out.json = parse_json(text)?;
                out.read_mgjson()?;
            }
        }
        Ok(out)
    }

    /// mgJSON: the length of the samples (seconds), `None` for other files.
    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    /// CSV / TSV: the number of data rows (AE's "Number of Rows").
    pub fn rows(&self) -> Option<usize> {
        matches!(self.format, DataFormat::Csv | DataFormat::Tsv)
            .then(|| self.table.len().saturating_sub(1))
    }

    /// The JSON value of a JSON file (`sourceData`).
    pub fn json(&self) -> &Json {
        &self.json
    }

    fn read_mgjson(&mut self) -> Result<(), String> {
        let outline = self
            .json
            .get("dataOutline")
            .ok_or("mgJSON without dataOutline")?;
        if !matches!(outline, Json::Array(_)) {
            return Err("mgJSON dataOutline must be an array".into());
        }
        let mut linear: FxHashMap<String, bool> = FxHashMap::default();
        fn walk(n: &Json, linear: &mut FxHashMap<String, bool>) {
            if let Json::Array(items) = n {
                for i in items {
                    walk(i, linear);
                }
                return;
            }
            if let Some(children) = n.get("children") {
                walk(children, linear);
            }
            if let Some(id) = n.get("sampleSetID").and_then(Json::as_str) {
                let lin = n.get("interpolation").and_then(Json::as_str) != Some("hold");
                linear.insert(id.to_owned(), lin);
            }
        }
        walk(outline, &mut linear);
        let timecode_rate = self
            .json
            .get("dynamicDataInfo")
            .and_then(|i| i.get("timecodeInfo"))
            .and_then(|t| t.get("frameRate"))
            .and_then(|r| match r {
                Json::Object(_) => {
                    let v = r.get("value").and_then(Json::as_f64)?;
                    let s = r.get("scale").and_then(Json::as_f64).unwrap_or(1.0);
                    Some(v / s.max(1e-9))
                }
                other => other.as_f64(),
            });
        let mut raw: Vec<(String, Vec<(f64, DataValue)>)> = Vec::new();
        if let Some(Json::Array(sets)) = self.json.get("dataDynamicSamples") {
            for set in sets {
                let Some(id) = set.get("sampleSetID").and_then(Json::as_str) else {
                    continue;
                };
                let mut samples = Vec::new();
                if let Some(Json::Array(list)) = set.get("samples") {
                    for s in list {
                        let t = s
                            .get("time")
                            .and_then(Json::as_str)
                            .and_then(|t| parse_time(t, timecode_rate));
                        let v = s.get("value").map(sample_value);
                        if let (Some(t), Some(v)) = (t, v) {
                            samples.push((t, v));
                        }
                    }
                }
                samples.sort_by(|a, b| a.0.total_cmp(&b.0));
                raw.push((id.to_owned(), samples));
            }
        }
        let origin = raw
            .iter()
            .filter_map(|(_, s)| s.first().map(|x| x.0))
            .fold(f64::INFINITY, f64::min);
        let end = raw
            .iter()
            .filter_map(|(_, s)| s.last().map(|x| x.0))
            .fold(f64::NEG_INFINITY, f64::max);
        if origin.is_finite() {
            self.duration = Some(end - origin);
        }
        for (id, samples) in raw {
            let lin = linear.get(&id).copied().unwrap_or(true);
            self.streams.insert(
                id,
                Stream {
                    times: samples.iter().map(|s| s.0 - origin).collect(),
                    values: samples.into_iter().map(|s| s.1).collect(),
                    linear: lin,
                },
            );
        }
        Ok(())
    }

    /// The rows of a data layer's Data group, below "Number of Rows" (CSV /
    /// TSV) and inside "Outline".
    pub fn outline(&self) -> Vec<OutlineNode> {
        match self.format {
            DataFormat::Json => json_outline(&self.json, &[], None),
            DataFormat::Csv | DataFormat::Tsv => {
                let Some(header) = self.table.first() else {
                    return Vec::new();
                };
                let columns = self.table.iter().map(Vec::len).max().unwrap_or(0);
                (0..columns)
                    .map(|c| {
                        let name = header
                            .get(c)
                            .filter(|h| !h.trim().is_empty())
                            .cloned()
                            .unwrap_or_else(|| format!("Column {}", c + 1));
                        let children = (1..self.table.len())
                            .map(|r| OutlineNode {
                                name: format!("{name} {}", r - 1),
                                path: vec![c, r - 1],
                                kind: NodeKind::Static {
                                    text: self
                                        .cell(c, r - 1)
                                        .is_none_or(|v| matches!(v, DataValue::String(_))),
                                },
                            })
                            .collect();
                        OutlineNode {
                            name,
                            path: vec![c],
                            kind: NodeKind::Group(children),
                        }
                    })
                    .collect()
            }
            DataFormat::Mgjson => match self.json.get("dataOutline") {
                Some(Json::Array(items)) => mg_outline(items, &[]),
                _ => Vec::new(),
            },
        }
    }

    fn cell(&self, column: usize, row: usize) -> Option<DataValue> {
        let s = self.table.get(row + 1)?.get(column)?;
        Some(match s.trim().parse::<f64>() {
            Ok(n) if !s.trim().is_empty() => DataValue::Number(n),
            _ => DataValue::String(s.clone()),
        })
    }

    /// `dataValue(path)` at `seconds` (mgJSON dynamic streams; other values
    /// do not change).
    pub fn value(&self, path: &[usize], seconds: f64) -> Option<DataValue> {
        match self.format {
            DataFormat::Json => {
                let mut v = &self.json;
                for &i in path {
                    v = v.child(i)?;
                }
                json_value(v)
            }
            DataFormat::Csv | DataFormat::Tsv => match path {
                [c, r] => self.cell(*c, *r),
                _ => None,
            },
            DataFormat::Mgjson => {
                let node = self.mg_node(path)?;
                match node.get("objectType").and_then(Json::as_str) {
                    Some("dataDynamic") => {
                        let s = self
                            .streams
                            .get(node.get("sampleSetID").and_then(Json::as_str)?)?;
                        s.at(seconds)
                    }
                    _ => node.get("value").map(sample_value),
                }
            }
        }
    }

    fn mg_node(&self, path: &[usize]) -> Option<&Json> {
        let mut items = self.json.get("dataOutline")?;
        let mut node = None;
        for &i in path {
            let n = items.child(i)?;
            node = Some(n);
            if let Some(children) = n.get("children") {
                items = children;
            }
        }
        node
    }

    fn stream(&self, path: &[usize]) -> Option<&Stream> {
        let node = self.mg_node(path)?;
        self.streams
            .get(node.get("sampleSetID").and_then(Json::as_str)?)
    }

    /// `dataKeyCount(path)`: samples of a dynamic stream (1 for a static one).
    pub fn key_count(&self, path: &[usize]) -> Option<usize> {
        match self.stream(path) {
            Some(s) => Some(s.times.len()),
            None => self.value(path, 0.0).map(|_| 1),
        }
    }

    /// `dataKeyTimes(path, t0, t1)`: sample times (seconds) in `[t0, t1]`.
    pub fn key_times(&self, path: &[usize], t0: Option<f64>, t1: Option<f64>) -> Vec<f64> {
        self.keys(path, t0, t1).map(|(t, _)| t).collect()
    }

    /// `dataKeyValues(path, t0, t1)`: sample values in `[t0, t1]`.
    pub fn key_values(&self, path: &[usize], t0: Option<f64>, t1: Option<f64>) -> Vec<DataValue> {
        self.keys(path, t0, t1).map(|(_, v)| v.clone()).collect()
    }

    fn keys(
        &self,
        path: &[usize],
        t0: Option<f64>,
        t1: Option<f64>,
    ) -> impl Iterator<Item = (f64, &DataValue)> {
        let s = self.stream(path);
        let (a, b) = (t0.unwrap_or(f64::NEG_INFINITY), t1.unwrap_or(f64::INFINITY));
        s.into_iter().flat_map(move |s| {
            s.times
                .iter()
                .copied()
                .zip(&s.values)
                .filter(move |(t, _)| *t >= a - 1e-9 && *t <= b + 1e-9)
        })
    }
}

impl Stream {
    fn at(&self, t: f64) -> Option<DataValue> {
        let n = self.times.len();
        if n == 0 {
            return None;
        }
        let i = self.times.partition_point(|x| *x <= t);
        if i == 0 {
            return Some(self.values[0].clone());
        }
        if i >= n {
            return Some(self.values[n - 1].clone());
        }
        let (a, b) = (&self.values[i - 1], &self.values[i]);
        if !self.linear {
            return Some(a.clone());
        }
        let (ta, tb) = (self.times[i - 1], self.times[i]);
        let k = if tb > ta { (t - ta) / (tb - ta) } else { 0.0 };
        Some(match (a, b) {
            (DataValue::Number(x), DataValue::Number(y)) => DataValue::Number(x + (y - x) * k),
            (DataValue::Array(x), DataValue::Array(y)) if x.len() == y.len() => {
                DataValue::Array(x.iter().zip(y).map(|(x, y)| x + (y - x) * k).collect())
            }
            _ => a.clone(),
        })
    }
}

fn json_value(v: &Json) -> Option<DataValue> {
    Some(match v {
        Json::Number(n) => DataValue::Number(*n),
        Json::String(s) => DataValue::String(s.clone()),
        Json::Bool(b) => DataValue::Number(f64::from(u8::from(*b))),
        Json::Array(a) if a.iter().all(|x| matches!(x, Json::Number(_))) => {
            DataValue::Array(a.iter().filter_map(Json::as_f64).collect())
        }
        _ => return None,
    })
}

/// An mgJSON sample or static value: numbers, number strings ("+010.00"),
/// strings, number arrays.
fn sample_value(v: &Json) -> DataValue {
    match v {
        Json::Number(n) => DataValue::Number(*n),
        Json::Bool(b) => DataValue::Number(f64::from(u8::from(*b))),
        Json::String(s) => match s.trim().parse::<f64>() {
            Ok(n) => DataValue::Number(n),
            Err(_) => DataValue::String(s.clone()),
        },
        Json::Array(a) => DataValue::Array(a.iter().filter_map(Json::as_f64).collect()),
        _ => DataValue::String(String::new()),
    }
}

/// JSON's Data group: arrays at the top as "dataOutline i", object members by
/// key, array members as "<key> i".
fn json_outline(v: &Json, path: &[usize], name: Option<&str>) -> Vec<OutlineNode> {
    let node = |name: String, i: usize, child: &Json| -> Option<OutlineNode> {
        let mut p = path.to_vec();
        p.push(i);
        Some(match child {
            Json::Array(_) | Json::Object(_) => {
                let children = json_outline(child, &p, Some(&name));
                OutlineNode {
                    name,
                    path: p,
                    kind: NodeKind::Group(children),
                }
            }
            Json::Null => return None,
            Json::String(_) => OutlineNode {
                name,
                path: p,
                kind: NodeKind::Static { text: true },
            },
            _ => OutlineNode {
                name,
                path: p,
                kind: NodeKind::Static { text: false },
            },
        })
    };
    match v {
        Json::Array(items) => items
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let n = match name {
                    Some(n) => format!("{n} {i}"),
                    None => format!("dataOutline {i}"),
                };
                node(n, i, c)
            })
            .collect(),
        Json::Object(members) => members
            .iter()
            .enumerate()
            .filter_map(|(i, (k, c))| node(k.clone(), i, c))
            .collect(),
        _ => Vec::new(),
    }
}

fn mg_outline(items: &[Json], path: &[usize]) -> Vec<OutlineNode> {
    items
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut p = path.to_vec();
            p.push(i);
            let name = n
                .get("displayName")
                .and_then(Json::as_str)
                .unwrap_or("Data")
                .to_owned();
            let ty = n
                .get("dataType")
                .and_then(|t| t.get("type"))
                .and_then(Json::as_str)
                .unwrap_or("");
            let text = matches!(ty, "string" | "paddedString");
            let kind = match n.get("objectType").and_then(Json::as_str) {
                Some("dataGroup") => NodeKind::Group(match n.get("children") {
                    Some(Json::Array(c)) => mg_outline(c, &p),
                    _ => Vec::new(),
                }),
                Some("dataDynamic") => NodeKind::Dynamic {
                    text,
                    decimals: n
                        .get("dataType")
                        .and_then(|t| t.get("numberStringProperties"))
                        .and_then(|t| t.get("pattern"))
                        .and_then(|t| t.get("digitsDecimal"))
                        .and_then(Json::as_f64)
                        .map(|d| d as u32),
                },
                _ => NodeKind::Static { text },
            };
            OutlineNode {
                name,
                path: p,
                kind,
            }
        })
        .collect()
}

/// CSV / TSV rows (quoted fields with doubled quotes, CRLF or LF).
fn parse_table(text: &str, sep: u8) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let b = text.as_bytes();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = Vec::new();
    let mut quoted = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if quoted {
            if c == b'"' {
                if b.get(i + 1) == Some(&b'"') {
                    field.push(b'"');
                    i += 1;
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == b'"' && field.is_empty() {
            quoted = true;
        } else if c == sep {
            row.push(String::from_utf8_lossy(&field).into_owned());
            field.clear();
        } else if c == b'\n' || c == b'\r' {
            if c == b'\r' && b.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            row.push(String::from_utf8_lossy(&field).into_owned());
            field.clear();
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(c);
        }
        i += 1;
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(String::from_utf8_lossy(&field).into_owned());
        rows.push(row);
    }
    rows.retain(|r| !(r.len() == 1 && r[0].trim().is_empty()));
    rows
}

/// Seconds of an mgJSON sample time: ISO 8601 UTC (`2020-01-01T00:00:01.500Z`)
/// or, with a timecode frame rate, `HH:MM:SS:FF`.
fn parse_time(t: &str, timecode_rate: Option<f64>) -> Option<f64> {
    let t = t.trim();
    if let Some(rate) = timecode_rate
        && t.matches(':').count() == 3
        && !t.contains('T')
    {
        let p: Vec<f64> = t
            .split([':', ';'])
            .map(|x| x.parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        return Some(p[0] * 3600.0 + p[1] * 60.0 + p[2] + p[3] / rate.max(1.0));
    }
    let (date, time) = t.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let time = time.trim_end_matches('Z');
    let (time, offset) = match time.rfind(['+', '-']) {
        Some(k) if k > 0 => {
            let (a, b) = time.split_at(k);
            let sign = if b.starts_with('-') { -1.0 } else { 1.0 };
            let mut hm = b[1..].split(':').map(|x| x.parse::<f64>().unwrap_or(0.0));
            let off = hm.next().unwrap_or(0.0) * 3600.0 + hm.next().unwrap_or(0.0) * 60.0;
            (a, sign * off)
        }
        _ => (time, 0.0),
    };
    let mut hms = time.split(':');
    let h: f64 = hms.next()?.parse().ok()?;
    let mi: f64 = hms.next()?.parse().ok()?;
    let s: f64 = hms.next().unwrap_or("0").parse().ok()?;
    // Days from the civil date (Howard Hinnant's algorithm).
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days as f64 * 86_400.0 + h * 3600.0 + mi * 60.0 + s - offset)
}

/// The parsed data of `text` (shared: each text is parsed once per process).
pub fn parsed(format: DataFormat, text: &str) -> Option<Arc<DataSource>> {
    type Cache = Mutex<FxHashMap<(DataFormat, u64, usize), Arc<DataSource>>>;
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    text.hash(&mut h);
    let key = (format, h.finish(), text.len());
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().ok()?.get(&key) {
        return Some(hit.clone());
    }
    let source = Arc::new(DataSource::parse(format, text).ok()?);
    let mut map = cache.lock().ok()?;
    if map.len() > 64 {
        map.clear();
    }
    map.insert(key, source.clone());
    Some(source)
}

/// The data of an `Asset` prim (data footage), if it is one.
pub fn of_asset(view: &crate::PrimView<'_>) -> Option<Arc<DataSource>> {
    let format = DataFormat::from_token(view.value(FORMAT)?.as_str()?)?;
    parsed(format, view.value(SOURCE)?.as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What AE 26.2.1 showed for the same files (aectl, 2026-12-02).
    #[test]
    fn outlines_and_values_match_ae() {
        let json = DataSource::parse(
            DataFormat::Json,
            r#"[{"Name":"Alpha","Value":10,"Color":[1,0,0]},{"Name":"Beta","Value":25.5,"Color":[0,1,0]}]"#,
        )
        .unwrap();
        let o = json.outline();
        assert_eq!(o[1].name, "dataOutline 1");
        let NodeKind::Group(members) = &o[0].kind else {
            panic!()
        };
        let names: Vec<&str> = members.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Name", "Value", "Color"], "file order, not sorted");
        let NodeKind::Group(color) = &members[2].kind else {
            panic!()
        };
        assert_eq!(color[1].name, "Color 1");
        assert_eq!(json.value(&[1, 1], 0.0), Some(DataValue::Number(25.5)));
        assert_eq!(
            json.value(&[1, 0], 0.0),
            Some(DataValue::String("Beta".into()))
        );

        let csv = DataSource::parse(
            DataFormat::Csv,
            "Name,Value,Score\nAlpha,10,3.5\nBeta,25.5,7\nGamma,40,1\n",
        )
        .unwrap();
        assert_eq!(csv.rows(), Some(3));
        // [column, row], header excluded.
        assert_eq!(
            csv.value(&[0, 0], 0.0),
            Some(DataValue::String("Alpha".into()))
        );
        assert_eq!(csv.value(&[1, 2], 0.0), Some(DataValue::Number(40.0)));
        assert_eq!(csv.outline()[2].name, "Score");

        let mg = DataSource::parse(
            DataFormat::Mgjson,
            r#"{"version":"MGJSON2.0.0","dataOutline":[
              {"objectType":"dataStatic","displayName":"Title","dataType":{"type":"string"},"value":"Ride","matchName":"title"},
              {"objectType":"dataDynamic","displayName":"Speed","sampleSetID":"s0","matchName":"speed",
               "dataType":{"type":"numberString","numberStringProperties":{"pattern":{"digitsInteger":3,"digitsDecimal":2,"isSigned":true}}},"interpolation":"linear"},
              {"objectType":"dataGroup","displayName":"GPS","matchName":"gps","children":[
                {"objectType":"dataDynamic","displayName":"Altitude","sampleSetID":"s1","matchName":"alt","dataType":{"type":"numberString"},"interpolation":"linear"}]}],
             "dataDynamicSamples":[
              {"sampleSetID":"s0","samples":[{"time":"2020-01-01T00:00:00.000Z","value":"+010.00"},{"time":"2020-01-01T00:00:01.000Z","value":"+020.00"},{"time":"2020-01-01T00:00:02.000Z","value":"+050.00"}]},
              {"sampleSetID":"s1","samples":[{"time":"2020-01-01T00:00:00.000Z","value":"+0100.0"},{"time":"2020-01-01T00:00:02.000Z","value":"+0300.0"}]}]}"#,
        )
        .unwrap();
        assert_eq!(mg.duration(), Some(2.0));
        assert_eq!(mg.value(&[0], 0.0), Some(DataValue::String("Ride".into())));
        assert_eq!(mg.value(&[1], 0.5), Some(DataValue::Number(15.0)));
        assert_eq!(mg.value(&[2, 0], 0.5), Some(DataValue::Number(150.0)));
        assert_eq!(mg.key_count(&[1]), Some(3));
        assert_eq!(mg.key_times(&[1], None, None), vec![0.0, 1.0, 2.0]);
        assert_eq!(
            mg.outline()[1].kind,
            NodeKind::Dynamic {
                text: false,
                decimals: Some(2)
            }
        );
    }
}

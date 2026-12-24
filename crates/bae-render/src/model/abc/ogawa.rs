//! The container of Alembic files written with Ogawa: groups and blocks of
//! data at places in the file, and in them Alembic's objects, properties and
//! samples in time. Written from the public description of the format and
//! files looked at; nothing of the C++ library.
//!
//! Only the structure is held. What a sample needs is read when it is asked
//! for, from its place in the file: files of several gigabytes are usual.

use std::fs::File;
use std::path::Path;

/// A block is data (else a group) where this bit of its place is set.
const DATA: u64 = 1 << 63;
/// A sample begins with the hash of its contents.
const HASH: u64 = 16;
/// The longest list, name or description read from a file.
const MOST_HEADER: u64 = 64 << 20;
/// Objects and properties read at most, and how deep they go.
const MOST_ENTRIES: usize = 1 << 20;
const DEEPEST: usize = 256;

type Result<T> = std::result::Result<T, String>;

fn broken(what: &str) -> String {
    format!("Alembic: {what}")
}

/// Reads anywhere in a file, from any thread.
struct Bytes {
    file: File,
    size: u64,
}

impl Bytes {
    fn read(&self, at: u64, into: &mut [u8]) -> Result<()> {
        if at
            .checked_add(into.len() as u64)
            .is_none_or(|end| end > self.size)
        {
            return Err(broken("the file is cut short"));
        }
        #[cfg(unix)]
        let done = std::os::unix::fs::FileExt::read_exact_at(&self.file, into, at);
        #[cfg(windows)]
        let done = {
            use std::os::windows::fs::FileExt;
            let (mut at, mut rest) = (at, &mut *into);
            loop {
                if rest.is_empty() {
                    break Ok(());
                }
                match self.file.seek_read(rest, at) {
                    Ok(0) => break Err(std::io::ErrorKind::UnexpectedEof.into()),
                    Ok(n) => {
                        rest = &mut rest[n..];
                        at += n as u64;
                    }
                    Err(e) => break Err(e),
                }
            }
        };
        done.map_err(|e: std::io::Error| broken(&e.to_string()))
    }

    fn number(&self, at: u64) -> Result<u64> {
        let mut b = [0; 8];
        self.read(at, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    /// The places a group lists.
    fn group(&self, place: u64) -> Result<Vec<u64>> {
        if place & DATA != 0 {
            return Err(broken("data where a group should be"));
        }
        if place == 0 {
            return Ok(Vec::new());
        }
        let count = self.number(place)?;
        if count > self.size.saturating_sub(place) / 8 || count * 8 > MOST_HEADER {
            return Err(broken("a list longer than the file"));
        }
        let mut raw = vec![0; count as usize * 8];
        self.read(place + 8, &mut raw)?;
        let place = |b: &[u8; 8]| u64::from_le_bytes(*b);
        Ok(raw.as_chunks::<8>().0.iter().map(place).collect())
    }

    /// Where the bytes of a block are, and how many.
    fn block(&self, place: u64) -> Result<(u64, u64)> {
        if place & DATA == 0 {
            return Err(broken("a group where data should be"));
        }
        let at = place & !DATA;
        if at == 0 {
            return Ok((0, 0));
        }
        let long = self.number(at)?;
        if long > self.size.saturating_sub(at + 8) {
            return Err(broken("data longer than the file"));
        }
        Ok((at + 8, long))
    }

    /// The bytes of a small block.
    fn header(&self, place: u64) -> Result<Vec<u8>> {
        let (at, long) = self.block(place)?;
        if long > MOST_HEADER {
            return Err(broken("a header too large"));
        }
        let mut out = vec![0; long as usize];
        self.read(at, &mut out)?;
        Ok(out)
    }
}

/// Takes numbers and names off the front of a header.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = (self.0.split_at_checked(n)).ok_or_else(|| broken("a header is cut short"))?;
        self.0 = b;
        Ok(a)
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self) -> Result<f64> {
        let b = self.take(8)?;
        Ok(f64::from_le_bytes(std::array::from_fn(|k| b[k])))
    }

    /// A number of one, two or four bytes.
    fn sized(&mut self, size: u32) -> Result<u32> {
        Ok(match size {
            0 => u32::from(self.take(1)?[0]),
            1 => {
                let b = self.take(2)?;
                u32::from(u16::from_le_bytes([b[0], b[1]]))
            }
            _ => self.u32()?,
        })
    }

    fn text(&mut self, n: u32) -> Result<String> {
        Ok(String::from_utf8_lossy(self.take(n as usize)?).into_owned())
    }
}

/// When the samples of a property are.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sampling {
    /// Seconds from one round of `times` to the next.
    cycle: f64,
    times: Vec<f64>,
}

impl Sampling {
    /// When the times just stand in a list.
    const LISTED: f64 = f64::MAX / 32.0;

    fn listed(&self) -> bool {
        self.cycle >= Self::LISTED
    }

    /// The time of sample `i`.
    pub fn time(&self, i: usize) -> f64 {
        let n = self.times.len().max(1);
        let first = self.times.first().copied().unwrap_or(0.0);
        if self.listed() {
            return self
                .times
                .get(i)
                .or(self.times.last())
                .copied()
                .unwrap_or(0.0);
        }
        self.times.get(i % n).copied().unwrap_or(first) + self.cycle * (i / n) as f64
    }

    /// The samples around `time` of `count`, and how far it is from the first
    /// to the second.
    pub fn around(&self, time: f64, count: usize) -> (usize, usize, f32) {
        let last = count.saturating_sub(1);
        let (mut low, mut high) = (0, last);
        if time <= self.time(0) || last == 0 {
            return (0, 0, 0.0);
        }
        if time >= self.time(last) {
            return (last, last, 0.0);
        }
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            if self.time(middle) <= time {
                low = middle;
            } else {
                high = middle;
            }
        }
        let (a, b) = (self.time(low), self.time(high));
        let part = ((time - a) / (b - a).max(1e-12)) as f32;
        // On a sample but for the last digits.
        match part {
            p if p < 1e-3 => (low, low, 0.0),
            p if p > 1.0 - 1e-3 => (high, high, 0.0),
            p => (low, high, p),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Compound,
    Scalar,
    Array,
}

/// What a property's numbers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Number {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F16,
    F32,
    F64,
    Text,
}

impl Number {
    fn of(code: u32) -> Option<Self> {
        use Number::*;
        Some(match code {
            0 | 1 => U8,
            2 => I8,
            3 => U16,
            4 => I16,
            5 => U32,
            6 => I32,
            7 => U64,
            8 => I64,
            9 => F16,
            10 => F32,
            11 => F64,
            12 | 13 => Text,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Property {
    pub name: String,
    /// `key=value;…`
    pub about: String,
    pub kind: Kind,
    pub number: Number,
    /// Numbers in an element.
    pub wide: usize,
    pub samples: usize,
    /// Samples before the first and from the last on are the same.
    first: usize,
    last: usize,
    pub sampling: usize,
    place: u64,
}

pub(super) struct Object {
    pub name: String,
    pub about: String,
    place: u64,
}

/// `key`'s value in a description.
pub(super) fn about<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split(';')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

pub(super) struct Archive {
    bytes: Bytes,
    top: u64,
    descriptions: Vec<String>,
    pub samplings: Vec<Sampling>,
    /// Blender wrote it.
    pub blenders: bool,
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let size = file.metadata().map_err(|e| broken(&e.to_string()))?.len();
        let bytes = Bytes { file, size };
        let mut head = [0; 16];
        let short = |_| broken("not an Alembic file");
        bytes.read(0, &mut head).map_err(short)?;
        if head[..4] == *b"\x89HDF" {
            return Err(OLD.into());
        }
        if head[..5] != *b"Ogawa" {
            return Err(broken("not an Alembic file"));
        }
        if head[5] != 0xff {
            return Err(broken("the program that wrote it did not finish"));
        }
        let root = bytes.group(u64::from_le_bytes(std::array::from_fn(|k| head[8 + k])))?;
        let part = |k: usize| (root.get(k).copied()).ok_or_else(|| broken("no contents"));
        let samplings = Self::read_samplings(&bytes.header(part(4)?)?)?;
        // `_ai_Application=Blender;_ai_DateWritten=…`
        let about = part(3).and_then(|p| bytes.header(p)).unwrap_or_default();
        let about = String::from_utf8_lossy(&about);
        let program = about
            .split(';')
            .find_map(|s| s.strip_prefix("_ai_Application="));
        let mut descriptions = vec![String::new()];
        let listed = bytes.header(part(5)?)?;
        let mut listed = Reader(&listed);
        while !listed.0.is_empty() {
            let long = listed.sized(0)?;
            descriptions.push(listed.text(long)?);
        }
        Ok(Self {
            top: part(2)?,
            bytes,
            descriptions,
            samplings,
            blenders: program.is_some_and(|p| p.starts_with("Blender")),
        })
    }

    fn read_samplings(data: &[u8]) -> Result<Vec<Sampling>> {
        let mut from = Reader(data);
        let mut out = Vec::new();
        while !from.0.is_empty() {
            let _most = from.u32()?;
            let cycle = from.f64()?;
            let count = from.u32()? as usize;
            if count > from.0.len() / 8 {
                return Err(broken("a list of times is cut short"));
            }
            let times = (0..count).map(|_| from.f64()).collect::<Result<Vec<_>>>()?;
            if !cycle.is_finite() || times.iter().any(|t| !t.is_finite()) {
                return Err(broken("times that are no numbers"));
            }
            out.push(Sampling { cycle, times });
        }
        Ok(out)
    }

    /// The object all others are in.
    pub fn top(&self) -> Object {
        Object {
            name: String::new(),
            about: String::new(),
            place: self.top,
        }
    }

    /// The objects in `object`, and its properties.
    pub fn inside(&self, object: &Object) -> Result<(Vec<Object>, Vec<Property>)> {
        let places = self.bytes.group(object.place)?;
        let properties = match places.first() {
            Some(&p) if p & DATA == 0 => self.properties(p)?,
            _ => Vec::new(),
        };
        let mut out = Vec::new();
        if let Some(&headers) = places.last().filter(|p| **p & DATA != 0) {
            let data = self.bytes.header(headers)?;
            // Two hashes at the end.
            let data = &data[..data.len().saturating_sub(32)];
            let mut from = Reader(data);
            while !from.0.is_empty() {
                let long = from.u32()?;
                let name = from.text(long)?;
                let index = from.sized(0)?;
                let about = match index {
                    0xff => {
                        let long = from.u32()?;
                        from.text(long)?
                    }
                    i => self.description(i)?,
                };
                let place = places.get(1 + out.len()).copied();
                let place = place.filter(|p| *p & DATA == 0);
                out.push(Object {
                    name,
                    about,
                    place: place.ok_or_else(|| broken("an object without contents"))?,
                });
                if out.len() > MOST_ENTRIES {
                    return Err(broken("too many objects"));
                }
            }
        }
        Ok((out, properties))
    }

    fn description(&self, index: u32) -> Result<String> {
        let text = self.descriptions.get(index as usize).cloned();
        text.ok_or_else(|| broken("a description that is not there"))
    }

    /// The properties of a compound one.
    pub fn members(&self, property: &Property) -> Result<Vec<Property>> {
        self.properties(property.place)
    }

    fn properties(&self, place: u64) -> Result<Vec<Property>> {
        let places = self.bytes.group(place)?;
        let Some(&headers) = places.last().filter(|p| **p & DATA != 0) else {
            return Ok(Vec::new());
        };
        let data = self.bytes.header(headers)?;
        let mut from = Reader(&data);
        let mut out: Vec<Property> = Vec::new();
        while !from.0.is_empty() {
            // Bits: 0–1 kind, 2–3 size of the numbers below, 4–7 what the
            // values are, 8 a sampling follows, 9 first and last changed
            // follow, 11 constant, 12–19 width, 20–27 description.
            let bits = from.u32()?;
            let size = bits >> 2 & 3;
            let kind = match bits & 3 {
                0 => Kind::Compound,
                1 => Kind::Scalar,
                _ => Kind::Array,
            };
            let mut new = Property {
                name: String::new(),
                about: String::new(),
                kind,
                number: Number::U8,
                wide: (bits >> 12 & 0xff) as usize,
                samples: 0,
                first: 0,
                last: 0,
                sampling: 0,
                place: 0,
            };
            if kind != Kind::Compound {
                let number = Number::of(bits >> 4 & 15);
                new.number = number.ok_or_else(|| broken("values of an unknown kind"))?;
                new.samples = from.sized(size)? as usize;
                if bits & 0x200 != 0 {
                    new.first = from.sized(size)? as usize;
                    new.last = from.sized(size)? as usize;
                } else if bits & 0x800 == 0 {
                    new.first = 1;
                    new.last = new.samples.saturating_sub(1);
                }
                if bits & 0x100 != 0 {
                    new.sampling = from.sized(size)? as usize;
                }
            }
            let long = from.sized(size)?;
            new.name = from.text(long)?;
            new.about = match bits >> 20 & 0xff {
                0xff => {
                    let long = from.sized(size)?;
                    from.text(long)?
                }
                i => self.description(i)?,
            };
            let place = places.get(out.len()).copied().filter(|p| *p & DATA == 0);
            new.place = place.ok_or_else(|| broken("a property without contents"))?;
            out.push(new);
            if out.len() > MOST_ENTRIES {
                return Err(broken("too many properties"));
            }
        }
        Ok(out)
    }

    /// The samples of a property, ready to be read.
    pub fn stream(&self, property: &Property) -> Result<Stream> {
        if property.kind == Kind::Compound {
            return Err(broken("a value was expected"));
        }
        if self.samplings.get(property.sampling).is_none() {
            return Err(broken("times that are not there"));
        }
        Ok(Stream {
            places: self.bytes.group(property.place)?,
            property: property.clone(),
        })
    }

    /// The bytes of sample `index` of a stream (none: it has no samples),
    /// appended to `out`. At most `most` bytes.
    pub fn read(&self, stream: &Stream, index: usize, most: u64, out: &mut Vec<u8>) -> Result<()> {
        let Some(place) = stream.place(index) else {
            return Ok(());
        };
        let (at, long) = self.bytes.block(place)?;
        if long <= HASH {
            return Ok(());
        }
        if long - HASH > most {
            return Err(broken("a sample is larger than there is room for"));
        }
        let begin = out.len();
        out.resize(begin + (long - HASH) as usize, 0);
        self.bytes.read(at + HASH, &mut out[begin..])
    }

    /// Sample `index` of points and the like, read straight to where it stays;
    /// `None` when its numbers are of another kind.
    pub fn triples(
        &self,
        stream: &Stream,
        index: usize,
        most: u64,
    ) -> Option<Result<Vec<[f32; 3]>>> {
        if stream.property.number != Number::F32 || cfg!(target_endian = "big") {
            return None;
        }
        let read = || {
            let Some(place) = stream.place(index) else {
                return Ok(Vec::new());
            };
            let (at, long) = self.bytes.block(place)?;
            let long = long.saturating_sub(HASH);
            if long > most {
                return Err(broken("a sample is larger than there is room for"));
            }
            let mut out = vec![[0.0f32; 3]; long as usize / 12];
            self.bytes
                .read(at + HASH, bytemuck::cast_slice_mut(&mut out))?;
            Ok(out)
        };
        Some(read())
    }

    /// The numbers of sample `index` as floats.
    pub fn floats(
        &self,
        stream: &Stream,
        index: usize,
        most: u64,
        out: &mut Vec<f32>,
    ) -> Result<()> {
        let mut raw = Vec::new();
        self.read(stream, index, most, &mut raw)?;
        match stream.property.number {
            Number::F32 => {
                let of = |b: &[u8; 4]| f32::from_le_bytes(*b);
                out.extend(raw.as_chunks::<4>().0.iter().map(of));
            }
            Number::F64 => {
                let of = |b: &[u8; 8]| f64::from_le_bytes(*b) as f32;
                out.extend(raw.as_chunks::<8>().0.iter().map(of));
            }
            Number::F16 => {
                let of = |b: &[u8; 2]| half::f16::from_le_bytes(*b).to_f32();
                out.extend(raw.as_chunks::<2>().0.iter().map(of));
            }
            Number::U8 => out.extend(raw.iter().map(|b| f32::from(*b) / 255.0)),
            _ => return Err(broken("numbers with a point were expected")),
        }
        Ok(())
    }

    /// The numbers of sample `index` as whole numbers of 32 bits.
    pub fn whole(&self, stream: &Stream, index: usize, most: u64) -> Result<Vec<u32>> {
        let mut raw = Vec::new();
        self.read(stream, index, most, &mut raw)?;
        Ok(match stream.property.number {
            Number::I32 | Number::U32 => {
                let of = |b: &[u8; 4]| u32::from_le_bytes(*b);
                raw.as_chunks::<4>().0.iter().map(of).collect()
            }
            Number::I16 | Number::U16 => {
                let of = |b: &[u8; 2]| u32::from(u16::from_le_bytes(*b));
                raw.as_chunks::<2>().0.iter().map(of).collect()
            }
            Number::U8 | Number::I8 => raw.iter().map(|b| u32::from(*b)).collect(),
            Number::I64 | Number::U64 => {
                let of = |b: &[u8; 8]| u64::from_le_bytes(*b) as u32;
                raw.as_chunks::<8>().0.iter().map(of).collect()
            }
            _ => return Err(broken("whole numbers were expected")),
        })
    }
}

/// Said of files from before Ogawa.
pub const OLD: &str = "Alembic: this file is of the old kind (HDF5). \
Export it again and choose Ogawa as its format.";

/// How deep objects are followed.
pub(super) const DEPTH: usize = DEEPEST;

/// A property and where its samples are.
pub(super) struct Stream {
    pub property: Property,
    places: Vec<u64>,
}

impl Stream {
    /// Which of the samples in the file sample `index` is: those that did not
    /// change are there once.
    pub fn kept(&self, index: usize) -> usize {
        let p = &self.property;
        let index = index.min(p.samples.saturating_sub(1));
        match index {
            _ if p.last == 0 => 0,
            i if i < p.first => 0,
            i if i >= p.last => p.last - p.first.min(p.last) + 1,
            i => i - p.first + 1,
        }
    }

    fn place(&self, index: usize) -> Option<u64> {
        if self.property.samples == 0 {
            return None;
        }
        // An array's sample is its data, then its size.
        let each = if self.property.kind == Kind::Array {
            2
        } else {
            1
        };
        self.places.get(self.kept(index) * each).copied()
    }

    /// Whether every sample is the same.
    pub fn still(&self) -> bool {
        self.property.samples <= 1 || self.property.last == 0
    }

    pub fn place_of(&self, index: usize) -> Option<u64> {
        self.place(index)
    }
}

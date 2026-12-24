//! Test-only reader. The two solid variants share a file, reader and executable.
//! No test instrumentation or alternative format is linked in a release package.
use super::{Archive, LIMIT, MAX_ENTRY};
use ruzstd::decoding::FrameDecoder;
use std::{path::Path, sync::Once, time::Instant};

const MAGIC: &[u8; 8] = b"BAESOL01";
const ROW: usize = 68;

struct Solid {
    bytes: Vec<u8>,
    index_end: usize,
    bounds: Vec<usize>,
}

fn int(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}

impl Solid {
    fn open(path: &Path) -> Option<Self> {
        let data = std::fs::read(path).ok()?;
        if !(48..=LIMIT).contains(&data.len()) || !data.starts_with(MAGIC) {
            return None;
        }
        let end = data.len() - 32;
        if blake3::hash(&data[..end]).as_bytes() != &data[end..] {
            return None;
        }
        let size = int(&data[8..]);
        if !(12..=LIMIT).contains(&size) {
            return None;
        }
        let mut bytes = vec![0; size];
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(LIMIT as u64);
        if decoder.decode_all(&data[12..end], &mut bytes).ok()? != size {
            return None;
        }
        let count = int(&bytes);
        let unique = int(&bytes[4..]);
        if count == 0 || unique > count || count > size / ROW || int(&bytes[8..]) != 0 {
            return None;
        }
        let index_end = 12 + count * ROW;
        let mut pos = index_end + unique * 4;
        let mut bounds = vec![pos];
        for word in bytes.get(index_end..pos)?.chunks_exact(4) {
            let len = int(word);
            if !(4..=MAX_ENTRY).contains(&len) {
                return None;
            }
            pos = pos.checked_add(len)?;
            bounds.push(pos);
        }
        (pos == size).then_some(Self {
            bytes,
            index_end,
            bounds,
        })
    }

    fn get(&self, key: &blake3::Hash) -> Option<Vec<u8>> {
        let (rows, _) = self.bytes[12..self.index_end].as_chunks::<ROW>();
        let i = rows
            .binary_search_by(|row| row[..32].cmp(key.as_bytes()))
            .ok()?;
        let row = &rows[i];
        let id = int(&row[64..]);
        let body = self
            .bytes
            .get(*self.bounds.get(id)?..*self.bounds.get(id + 1)?)?;
        (body.starts_with(b"DXBC")
            && blake3::keyed_hash(key.as_bytes(), body).as_bytes() == &row[32..64])
            .then(|| body.to_vec())
    }
}

enum Storage {
    Solid(Solid),
    Frames(Archive),
}

pub struct Trial {
    storage: Storage,
    first: Once,
}

impl Trial {
    pub fn eager() -> bool {
        std::env::var("TINY_FXC").as_deref() == Ok("eager")
    }

    pub fn open(path: &Path) -> Option<Self> {
        let start = Instant::now();
        let storage = if std::env::var("TINY_FXC").as_deref() == Ok("frames") {
            Storage::Frames(Archive::open(path)?)
        } else {
            Storage::Solid(Solid::open(path)?)
        };
        eprintln!("FXC_OPEN_US {}", start.elapsed().as_micros());
        Some(Self {
            storage,
            first: Once::new(),
        })
    }

    pub fn get(&self, key: &blake3::Hash) -> Option<Vec<u8>> {
        let start = Instant::now();
        let body = match &self.storage {
            Storage::Frames(reader) => reader.get(key)?,
            Storage::Solid(reader) => reader.get(key)?,
        };
        self.first
            .call_once(|| eprintln!("FXC_FIRST_US {}", start.elapsed().as_micros()));
        Some(body)
    }
}

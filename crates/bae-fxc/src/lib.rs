//! Shipped FXC bytecode, distinct from the per-user compiler cache.
//! Each key retains the original keyed checksum. Equal DXBC bodies share a
//! frame; all frames share a dictionary. Only the requested frame is decoded.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use ruzstd::decoding::{Dictionary, FrameDecoder};

#[cfg(feature = "pack")]
mod pack;
#[cfg(feature = "pack")]
pub use pack::pack;

pub const MAX_ENTRY: usize = 4 << 20;
const LIMIT: usize = 64 << 20;
const DICTIONARY: usize = 112_640;
const MAGIC: &[u8; 8] = b"BAEFXC01";
const HEADER: usize = 16;
// Key, keyed checksum, frame start, frame length and uncompressed length.
const ROW: usize = 32 + 32 + 4 + 4 + 4;

pub struct Archive {
    bytes: Vec<u8>,
    index_end: usize,
    data_start: usize,
    decoder: Mutex<FrameDecoder>,
}

fn number(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}

impl Archive {
    pub fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if size > LIMIT {
            return None;
        }
        let mut bytes = vec![0; size];
        file.take(LIMIT as u64).read_exact(&mut bytes).ok()?;
        Self::parse(bytes)
    }

    fn parse(bytes: Vec<u8>) -> Option<Self> {
        if !(HEADER + ROW + 32..=LIMIT).contains(&bytes.len()) || !bytes.starts_with(MAGIC) {
            return None;
        }
        let data_end = bytes.len() - 32;
        if blake3::hash(&bytes[..data_end]).as_bytes() != &bytes[data_end..] {
            return None;
        }
        let count = number(&bytes[8..]);
        let dict_len = number(&bytes[12..]);
        if count == 0 || count > data_end / ROW || dict_len > DICTIONARY {
            return None;
        }
        let index_end = HEADER + count * ROW;
        let data_start = index_end + dict_len;
        if data_start >= data_end {
            return None;
        }
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(MAX_ENTRY as u64);
        if dict_len != 0 {
            let dict = Dictionary::decode_dict(&bytes[index_end..data_start]).ok()?;
            decoder.add_dict(dict).ok()?;
        }
        Some(Self {
            bytes,
            index_end,
            data_start,
            decoder: Mutex::new(decoder),
        })
    }

    pub fn get(&self, key: &blake3::Hash) -> Option<Vec<u8>> {
        let (rows, _) = self.bytes[HEADER..self.index_end].as_chunks::<ROW>();
        let i = rows
            .binary_search_by(|row| row[..32].cmp(key.as_bytes()))
            .ok()?;
        let row = &rows[i];
        let offset = number(&row[64..]);
        let compressed = number(&row[68..]);
        let size = number(&row[72..]);
        if !(4..=MAX_ENTRY).contains(&size) {
            return None;
        }
        let frames = &self.bytes[self.data_start..self.bytes.len() - 32];
        let frame = frames.get(offset..offset.checked_add(compressed)?)?;
        let mut bytes = vec![0; size];
        let written = self
            .decoder
            .lock()
            .ok()?
            .decode_all(frame, &mut bytes)
            .ok()?;
        (written == size
            && bytes.starts_with(b"DXBC")
            && blake3::keyed_hash(key.as_bytes(), &bytes).as_bytes() == &row[32..64])
            .then_some(bytes)
    }
}

#[cfg(all(test, feature = "pack"))]
mod tests {
    use super::*;

    #[test]
    fn shared_frames_and_dictionary() {
        let dir = tempfile::tempdir().unwrap();
        let mut records = Vec::new();
        for i in 0u32..128 {
            let key = blake3::hash(&i.to_le_bytes());
            let mut body = b"DXBC".to_vec();
            for j in 0u32..2048 {
                body.extend_from_slice(&(j ^ (i / 2 + j % 7)).to_le_bytes());
            }
            let mut record = blake3::keyed_hash(key.as_bytes(), &body)
                .as_bytes()
                .to_vec();
            record.extend_from_slice(&body);
            std::fs::write(dir.path().join(format!("{key}.dxbc")), record).unwrap();
            records.push((key, body));
        }
        let bytes = pack(dir.path()).unwrap();
        let archive = Archive::parse(bytes).unwrap();
        assert!(archive.data_start > archive.index_end);
        let (rows, _) = archive.bytes[HEADER..archive.index_end].as_chunks::<ROW>();
        let offsets: std::collections::BTreeSet<_> =
            rows.iter().map(|r| number(&r[64..])).collect();
        assert_eq!(offsets.len(), 64);
        for (key, body) in records.iter().rev() {
            assert_eq!(archive.get(key).as_ref(), Some(body));
        }
        assert!(archive.get(&blake3::hash(b"missing")).is_none());
        let mut bytes = archive.bytes;
        bytes[HEADER + 12] ^= 1;
        assert!(Archive::parse(bytes.clone()).is_none());
        bytes.truncate(HEADER);
        assert!(Archive::parse(bytes).is_none());
    }
}

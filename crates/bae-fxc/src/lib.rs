//! Shipped FXC bytecode, distinct from the per-user compiler cache.
//! Each key retains the original keyed checksum. Equal DXBC bodies share a
//! frame; all frames share a dictionary. Only the requested frame is decoded.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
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

pub struct Archive<R = File> {
    index: Vec<[u8; ROW]>,
    data_start: usize,
    data_end: usize,
    reader: Mutex<Reader<R>>,
}

struct Reader<R> {
    source: R,
    frame: Vec<u8>,
    decoder: FrameDecoder,
}

fn number(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}

impl Archive {
    pub fn open(path: &Path) -> Option<Self> {
        Self::parse(File::open(path).ok()?)
    }
}

impl<R: Read + Seek> Archive<R> {
    fn parse(mut source: R) -> Option<Self> {
        let size = usize::try_from(source.seek(SeekFrom::End(0)).ok()?).ok()?;
        if !(HEADER + ROW + 32..=LIMIT).contains(&size) {
            return None;
        }
        source.rewind().ok()?;
        let mut header = [0; HEADER];
        source.read_exact(&mut header).ok()?;
        if !header.starts_with(MAGIC) {
            return None;
        }
        let data_end = size - 32;
        let count = number(&header[8..]);
        let dict_len = number(&header[12..]);
        if count == 0 || count > data_end / ROW || dict_len > DICTIONARY {
            return None;
        }
        let data_start = HEADER + count * ROW + dict_len;
        if data_start >= data_end {
            return None;
        }

        // Validate the same bytes as the packager, but keep only the index
        // and dictionary. Requests read one compressed frame from the file.
        let mut index = vec![[0; ROW]; count];
        source.read_exact(index.as_flattened_mut()).ok()?;
        let mut dictionary = vec![0; dict_len];
        source.read_exact(&mut dictionary).ok()?;
        let mut hash = blake3::Hasher::new();
        hash.update(&header);
        hash.update(index.as_flattened());
        hash.update(&dictionary);
        hash.update_reader(source.by_ref().take((data_end - data_start) as u64))
            .ok()?;
        let mut tag = [0; 32];
        source.read_exact(&mut tag).ok()?;
        if hash.finalize().as_bytes() != &tag {
            return None;
        }

        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(MAX_ENTRY as u64);
        if dict_len != 0 {
            decoder
                .add_dict(Dictionary::decode_dict(&dictionary).ok()?)
                .ok()?;
        }
        Some(Self {
            index,
            data_start,
            data_end,
            reader: Mutex::new(Reader {
                source,
                frame: Vec::new(),
                decoder,
            }),
        })
    }

    pub fn get(&self, key: &blake3::Hash) -> Option<Vec<u8>> {
        let i = self
            .index
            .binary_search_by(|row| row[..32].cmp(key.as_bytes()))
            .ok()?;
        let row = &self.index[i];
        let start = self.data_start.checked_add(number(&row[64..]))?;
        let compressed = number(&row[68..]);
        let size = number(&row[72..]);
        if !(4..=MAX_ENTRY).contains(&size)
            || compressed == 0
            || start.checked_add(compressed)? > self.data_end
        {
            return None;
        }
        let mut bytes = vec![0; size];
        let written = {
            let mut reader = self.reader.lock().ok()?;
            let Reader {
                source,
                frame,
                decoder,
            } = &mut *reader;
            source.seek(SeekFrom::Start(start as u64)).ok()?;
            frame.resize(compressed, 0);
            source.read_exact(frame).ok()?;
            decoder.decode_all(frame, &mut bytes).ok()?
        };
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
        let mut bytes = pack(dir.path()).unwrap();
        let path = dir.path().join("shaders.fxc");
        std::fs::write(&path, &bytes).unwrap();
        let archive = Archive::open(&path).unwrap();
        assert!(archive.data_start > HEADER + ROW * archive.index.len());
        let offsets: std::collections::BTreeSet<_> =
            archive.index.iter().map(|r| number(&r[64..])).collect();
        assert_eq!(offsets.len(), 64);
        std::thread::scope(|scope| {
            for subset in records.chunks(32) {
                let archive = &archive;
                scope.spawn(move || {
                    for (key, body) in subset.iter().rev() {
                        assert_eq!(archive.get(key).as_ref(), Some(body));
                    }
                });
            }
        });
        assert!(archive.get(&blake3::hash(b"missing")).is_none());
        File::create(&path).unwrap();
        assert!(archive.get(&records[0].0).is_none());
        drop(archive);
        bytes[HEADER + 12] ^= 1;
        assert!(Archive::parse(std::io::Cursor::new(&bytes)).is_none());
        bytes.truncate(HEADER);
        assert!(Archive::parse(std::io::Cursor::new(&bytes)).is_none());
    }
}

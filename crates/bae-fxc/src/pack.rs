use std::collections::BTreeMap;
use std::io::{self, Error};
use std::path::Path;

use super::{Archive, DICTIONARY, HEADER, LIMIT, MAGIC, MAX_ENTRY, ROW};

/// Build from the exact records emitted by the Windows compiler. Do not ship
/// anything that the application's decoder cannot restore byte for byte.
pub fn pack(records: &Path) -> io::Result<Vec<u8>> {
    let mut items = BTreeMap::new();
    for file in std::fs::read_dir(records)? {
        let path = file?.path();
        if path.extension().is_none_or(|ext| ext != "dxbc") {
            continue;
        }
        let key = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|name| blake3::Hash::from_hex(name).ok())
            .ok_or_else(|| Error::other("invalid shader key"))?;
        let record = std::fs::read(path)?;
        if !(36..=MAX_ENTRY + 32).contains(&record.len())
            || !record[32..].starts_with(b"DXBC")
            || blake3::keyed_hash(key.as_bytes(), &record[32..]).as_bytes() != &record[..32]
        {
            return Err(Error::other("invalid baked shader"));
        }
        if items.insert(*key.as_bytes(), record).is_some() {
            return Err(Error::other("duplicate shader key"));
        }
    }
    if items.is_empty() || items.len() > LIMIT / ROW {
        return Err(Error::other("invalid shader count"));
    }

    let mut frames = BTreeMap::new();
    for record in items.values() {
        frames.insert(&record[32..], (0, 0));
    }
    let samples: Vec<_> = frames.keys().copied().collect();
    // A small set (e.g. a one-shader package test) cannot train a dictionary.
    let dictionary = if samples.len() >= 32
        && samples.iter().map(|s| s.len()).sum::<usize>() >= DICTIONARY * 4
    {
        zstd::dict::from_samples(&samples, DICTIONARY)?
    } else {
        Vec::new()
    };
    let mut compressor = zstd::bulk::Compressor::with_dictionary(19, &dictionary)?;
    let mut bytes = Vec::with_capacity(HEADER + ROW * items.len() + dictionary.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&(items.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(dictionary.len() as u32).to_le_bytes());
    let index_end = HEADER + ROW * items.len();
    bytes.resize(index_end, 0);
    bytes.extend_from_slice(&dictionary);
    let data_start = bytes.len();
    for (body, location) in &mut frames {
        let encoded = compressor.compress(body)?;
        *location = ((bytes.len() - data_start) as u32, encoded.len() as u32);
        bytes.extend_from_slice(&encoded);
        if bytes.len() + 32 > LIMIT {
            return Err(Error::other("shader package too large"));
        }
    }
    let (rows, _) = bytes[HEADER..index_end].as_chunks_mut::<ROW>();
    for (row, (key, record)) in rows.iter_mut().zip(&items) {
        let (start, len) = frames[&record[32..]];
        row[..32].copy_from_slice(key);
        row[32..64].copy_from_slice(&record[..32]);
        row[64..68].copy_from_slice(&start.to_le_bytes());
        row[68..72].copy_from_slice(&len.to_le_bytes());
        row[72..].copy_from_slice(&((record.len() - 32) as u32).to_le_bytes());
    }
    bytes.extend_from_slice(blake3::hash(&bytes).as_bytes());
    let archive = Archive::parse(std::io::Cursor::new(&bytes))
        .ok_or_else(|| Error::other("invalid shader package"))?;
    for (key, record) in items {
        if archive.get(&key.into()).as_deref() != Some(&record[32..]) {
            return Err(Error::other("shader package did not round trip"));
        }
    }
    drop(archive);
    Ok(bytes)
}

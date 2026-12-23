//! PDF files that open without a password but say what may be done with them (ISO 32000-1 §7.6,
//! the standard security handler): everything in them is encrypted with a key that anybody can
//! work out. A file that needs a password stays closed, and so does one that may not be copied
//! from.

use super::lexer::{Dict, Obj, Stream};
use crate::error::Error;

/// What a password is filled up with; the whole of an empty one.
const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// The permission to copy what is in the document (bit 5 of `/P`).
const COPY: i64 = 1 << 4;

/// The key of a file.
pub(super) struct Key {
    key: Vec<u8>,
    strings: bool,
    streams: bool,
}

impl Key {
    /// `encrypt` with its entries resolved; `id` is the first half of the file's `/ID`.
    pub fn new(encrypt: &Dict, id: &[u8]) -> Result<Key, Error> {
        let unsupported = |why: &str| Error::Unsupported(why.into());
        let number = |key: &[u8]| encrypt.get(key).and_then(Obj::as_i64);
        let text = |key: &[u8]| match encrypt.get(key) {
            Some(Obj::Str(s)) => s.as_slice(),
            _ => &[],
        };
        let version = number(b"V").unwrap_or(0);
        let revision = number(b"R").unwrap_or(0);
        let standard = encrypt.get(b"Filter").and_then(Obj::as_name) == Some(b"Standard");
        // Which of the file's filters are RC4; the names of version 4 stand for others.
        let rc4 = |of: &[u8]| {
            let name = encrypt.get(of).and_then(Obj::as_name)?;
            let filters = encrypt.get(b"CF").and_then(Obj::as_dict)?;
            let method = filters.get(name)?.as_dict()?.get(b"CFM")?.as_name()?;
            Some(method == b"V2")
        };
        let identity = |of: &[u8]| {
            let name = encrypt.get(of).and_then(Obj::as_name);
            name.is_none_or(|n| n == b"Identity")
        };
        let ciphers = match version {
            1 | 2 => Some((true, true)),
            4 => (|| {
                let used = |of| match identity(of) {
                    true => Some(false),
                    false => rc4(of).filter(|rc4| *rc4),
                };
                Some((used(b"StrF")?, used(b"StmF")?))
            })(),
            _ => None,
        };
        let known = standard && (2..=4).contains(&revision);
        let Some((strings, streams)) = ciphers.filter(|_| known) else {
            return Err(unsupported("PDF files encrypted this way"));
        };
        let permissions = number(b"P").unwrap_or(0);
        let length = match revision {
            2 => 5,
            _ => (number(b"Length").unwrap_or(40) / 8).clamp(5, 16) as usize,
        };
        let mut hashed = PADDING.to_vec();
        hashed.extend(text(b"O").iter().take(32));
        hashed.extend((permissions as u32).to_le_bytes());
        hashed.extend(id);
        if revision >= 4 && encrypt.get(b"EncryptMetadata") == Some(&Obj::Bool(false)) {
            hashed.extend([0xFF; 4]);
        }
        let mut key = md5::compute(hashed).0;
        if revision >= 3 {
            for _ in 0..50 {
                key = md5::compute(&key[..length]).0;
            }
        }
        let key = key[..length].to_vec();
        // `/U` is made with the key: whether an empty password was right.
        let user = match revision {
            2 => rc4_of(&key, &PADDING),
            _ => {
                let mut made = md5::compute([&PADDING[..], id].concat()).0.to_vec();
                for i in 0..20 {
                    let key: Vec<u8> = key.iter().map(|k| k ^ i).collect();
                    made = rc4_of(&key, &made);
                }
                made
            }
        };
        if !text(b"U").starts_with(&user) {
            return Err(unsupported("PDF files that need a password"));
        }
        if permissions & COPY == 0 {
            return Err(unsupported("PDF files that may not be copied from"));
        }
        Ok(Key {
            key,
            strings,
            streams,
        })
    }

    /// Object `number`, as it was written into the file, in clear.
    pub fn open(&self, obj: Obj, number: u32, generation: u16) -> Obj {
        let mut key = self.key.clone();
        key.extend(&number.to_le_bytes()[..3]);
        key.extend(generation.to_le_bytes());
        let key = &md5::compute(key).0[..(self.key.len() + 5).min(16)];
        match obj {
            // Cross-references are not encrypted: they are read to find the key.
            Obj::Stream(s) if s.dict.get(b"Type").and_then(Obj::as_name) == Some(b"XRef") => {
                Obj::Stream(s)
            }
            Obj::Stream(s) => {
                let data = match self.streams {
                    true => rc4_of(key, &s.data),
                    false => s.data.clone(),
                };
                let dict = self.dict(s.dict.clone(), key);
                Obj::Stream(Stream { dict, data }.into())
            }
            other => self.strings(other, key),
        }
    }

    fn strings(&self, obj: Obj, key: &[u8]) -> Obj {
        match obj {
            Obj::Str(s) if self.strings => Obj::Str(rc4_of(key, &s)),
            Obj::Array(a) => Obj::Array(a.into_iter().map(|o| self.strings(o, key)).collect()),
            Obj::Dict(d) => Obj::Dict(self.dict(d, key)),
            other => other,
        }
    }

    fn dict(&self, dict: Dict, key: &[u8]) -> Dict {
        let open = |(name, value)| (name, self.strings(value, key));
        Dict(dict.0.into_iter().map(open).collect())
    }
}

/// `data` through RC4, which goes both ways.
fn rc4_of(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0_u8;
    for i in 0..256 {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0_u8, 0_u8);
    let mut next = || {
        i = i.wrapping_add(1);
        let a = state[usize::from(i)];
        j = j.wrapping_add(a);
        let b = state[usize::from(j)];
        state[usize::from(i)] = b;
        state[usize::from(j)] = a;
        state[usize::from(a.wrapping_add(b))]
    };
    data.iter().map(|d| d ^ next()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc4_is_what_others_have() {
        let made = rc4_of(b"Key", b"Plaintext");
        assert_eq!(made, [0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3]);
        assert_eq!(rc4_of(b"Key", &made), b"Plaintext");
    }
}

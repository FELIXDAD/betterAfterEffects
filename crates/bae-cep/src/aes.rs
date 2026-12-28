//! AES (FIPS 197) for Node's `createCipheriv`: panels keep their settings with it, and
//! read what their servers send. The page holds what is left over between calls; each call
//! here takes whole blocks (`ctr`: the last may be short).

use std::sync::OnceLock;

type Block = [u8; 16];

/// The substitution and its inverse.
fn boxes() -> &'static ([u8; 256], [u8; 256]) {
    static BOXES: OnceLock<([u8; 256], [u8; 256])> = OnceLock::new();
    BOXES.get_or_init(|| {
        let (mut there, mut back) = ([0u8; 256], [0u8; 256]);
        // p runs through the field as the powers of 3, q as those of its inverse.
        let (mut p, mut q) = (1u8, 1u8);
        loop {
            p ^= double(p);
            q ^= q << 1;
            q ^= q << 2;
            q ^= q << 4;
            if q & 0x80 != 0 {
                q ^= 0x09;
            }
            let s = (1..5).fold(q, |s, n| s ^ q.rotate_left(n)) ^ 0x63;
            there[usize::from(p)] = s;
            if p == 1 {
                break;
            }
        }
        there[0] = 0x63;
        for (from, &to) in (0..=255).zip(&there) {
            back[usize::from(to)] = from;
        }
        (there, back)
    })
}

/// Twice `x` in the field.
fn double(x: u8) -> u8 {
    x << 1 ^ if x & 0x80 == 0 { 0 } else { 0x1b }
}

fn times(mut x: u8, by: u8) -> u8 {
    let mut sum = 0;
    for bit in 0..4 {
        if by >> bit & 1 == 1 {
            sum ^= x;
        }
        x = double(x);
    }
    sum
}

fn xor(a: &mut Block, b: &[u8]) {
    a.iter_mut().zip(b).for_each(|(a, b)| *a ^= b);
}

pub struct Aes {
    rounds: Vec<Block>,
}

impl Aes {
    /// `None`: a key is 16, 24 or 32 bytes.
    pub fn new(key: &[u8]) -> Option<Self> {
        if !matches!(key.len(), 16 | 24 | 32) {
            return None;
        }
        let s = &boxes().0;
        let n = key.len() / 4;
        let mut words = key.as_chunks::<4>().0.to_vec();
        let mut constant = 1;
        for i in n..4 * (n + 7) {
            let mut word = words[i - 1];
            if i % n == 0 {
                word.rotate_left(1);
            }
            if i % n == 0 || n == 8 && i % n == 4 {
                word = word.map(|b| s[usize::from(b)]);
            }
            if i % n == 0 {
                word[0] ^= constant;
                constant = double(constant);
            }
            let before = words[i - n];
            words.push([0, 1, 2, 3].map(|j| word[j] ^ before[j]));
        }
        let rounds = words
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| std::array::from_fn(|i| w[i / 4][i % 4]))
            .collect();
        Some(Self { rounds })
    }

    pub fn encrypt(&self, block: &mut Block) {
        let s = &boxes().0;
        let last = self.rounds.len() - 1;
        xor(block, &self.rounds[0]);
        for (i, round) in self.rounds.iter().enumerate().skip(1) {
            // Bytes are substituted and the rows shifted in one.
            let from = *block;
            *block = std::array::from_fn(|k| s[usize::from(from[(k + k % 4 * 4) % 16])]);
            if i != last {
                for column in block.as_chunks_mut::<4>().0 {
                    let all = column.iter().fold(0, |a, b| a ^ b);
                    let first = column[0];
                    for k in 0..4 {
                        let next = if k == 3 { first } else { column[k + 1] };
                        column[k] ^= all ^ double(column[k] ^ next);
                    }
                }
            }
            xor(block, round);
        }
    }

    pub fn decrypt(&self, block: &mut Block) {
        let s = &boxes().1;
        for (i, round) in self.rounds.iter().enumerate().skip(1).rev() {
            xor(block, round);
            if i != self.rounds.len() - 1 {
                for column in block.as_chunks_mut::<4>().0 {
                    let c = *column;
                    for (k, out) in column.iter_mut().enumerate() {
                        *out = times(c[k], 14)
                            ^ times(c[(k + 1) % 4], 11)
                            ^ times(c[(k + 2) % 4], 13)
                            ^ times(c[(k + 3) % 4], 9);
                    }
                }
            }
            let from = *block;
            *block = std::array::from_fn(|k| s[usize::from(from[(k + 16 - k % 4 * 4) % 16])]);
        }
        xor(block, &self.rounds[0]);
    }

    /// `data` in `mode` (`ecb`, `cbc`, `ctr`), and what the next call takes for `iv`.
    /// `None`: another mode, an `iv` or a length that does not fit.
    pub fn run(&self, mode: &str, decrypt: bool, iv: &[u8], data: &[u8]) -> Option<Ran> {
        let mut iv: Block = match mode {
            "ecb" => [0; 16],
            _ => iv.try_into().ok()?,
        };
        if mode != "ctr" && !data.len().is_multiple_of(16) {
            return None;
        }
        let mut out = Vec::with_capacity(data.len());
        for part in data.chunks(16) {
            let mut block = [0; 16];
            block[..part.len()].copy_from_slice(part);
            match (mode, decrypt) {
                ("ecb", false) => self.encrypt(&mut block),
                ("ecb", true) => self.decrypt(&mut block),
                ("cbc", false) => {
                    xor(&mut block, &iv);
                    self.encrypt(&mut block);
                    iv = block;
                }
                ("cbc", true) => {
                    let next = block;
                    self.decrypt(&mut block);
                    xor(&mut block, &iv);
                    iv = next;
                }
                ("ctr", _) => {
                    let mut stream = iv;
                    self.encrypt(&mut stream);
                    xor(&mut block, &stream);
                    iv = u128::from_be_bytes(iv).wrapping_add(1).to_be_bytes();
                }
                _ => return None,
            }
            out.extend(&block[..part.len()]);
        }
        Some(Ran { out, iv })
    }

    /// Galois/counter mode: the counter the text begins after, and the tag of `text` (as
    /// it is encrypted) with `also`.
    pub fn gcm(&self, iv: &[u8], also: &[u8], text: &[u8]) -> (Block, Block) {
        let mut key = [0; 16];
        self.encrypt(&mut key);
        let key = u128::from_be_bytes(key);
        let bits = |bytes: &[u8]| (bytes.len() as u128) * 8;
        let hash = |parts: [&[u8]; 2], lengths: u128| {
            let mut sum = 0;
            for part in parts.iter().flat_map(|p| p.chunks(16)) {
                let mut block = [0; 16];
                block[..part.len()].copy_from_slice(part);
                sum = multiply(sum ^ u128::from_be_bytes(block), key);
            }
            multiply(sum ^ lengths, key)
        };
        let start = match iv.len() {
            12 => {
                let mut start = [0; 16];
                start[..12].copy_from_slice(iv);
                start[15] = 1;
                start
            }
            _ => hash([&[], iv], bits(iv)).to_be_bytes(),
        };
        let mut tag = start;
        self.encrypt(&mut tag);
        let sum = hash([also, text], bits(also) << 64 | bits(text));
        xor(&mut tag, &sum.to_be_bytes());
        (start, tag)
    }
}

pub struct Ran {
    pub out: Vec<u8>,
    pub iv: Block,
}

/// The product in GCM's field, whose first bit is the highest.
fn multiply(x: u128, mut y: u128) -> u128 {
    let mut sum = 0;
    for bit in (0..128).rev() {
        if x >> bit & 1 == 1 {
            sum ^= y;
        }
        let carry = y & 1;
        y >>= 1;
        if carry == 1 {
            y ^= 0xe1 << 120;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    /// FIPS 197, appendix C.
    #[test]
    fn the_standards_blocks() {
        let key = bytes("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f");
        let plain = bytes("00112233445566778899aabbccddeeff");
        for (length, sealed) in [
            (16, "69c4e0d86a7b0430d8cdb78070b4c55a"),
            (24, "dda97ca4864cdfe06eaf70a0ec0d7191"),
            (32, "8ea2b7ca516745bfeafc49904b496089"),
        ] {
            let aes = Aes::new(&key[..length]).unwrap();
            let sealed = bytes(sealed);
            assert_eq!(aes.run("ecb", false, &[], &plain).unwrap().out, sealed);
            assert_eq!(aes.run("ecb", true, &[], &sealed).unwrap().out, plain);
        }
        assert!(Aes::new(&key[..15]).is_none());
    }

    /// NIST SP 800-38A (F.2.1, F.5.1): two blocks at once, and one after the other.
    #[test]
    fn chained_blocks_go_on_where_they_stopped() {
        let aes = Aes::new(&bytes("2b7e151628aed2a6abf7158809cf4f3c")).unwrap();
        let plain = bytes("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let cbc = "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2";
        let ctr = "874d6191b620e3261bef6864990db6ce9806f66b7970fdff8617187bb9fffdff";
        for (mode, iv, sealed) in [
            ("cbc", "000102030405060708090a0b0c0d0e0f", cbc),
            ("ctr", "f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff", ctr),
        ] {
            let (iv, sealed) = (bytes(iv), bytes(sealed));
            assert_eq!(aes.run(mode, false, &iv, &plain).unwrap().out, sealed);
            let first = aes.run(mode, false, &iv, &plain[..16]).unwrap();
            let second = aes.run(mode, false, &first.iv, &plain[16..]).unwrap();
            assert_eq!([first.out, second.out].concat(), sealed);
            assert_eq!(aes.run(mode, true, &iv, &sealed).unwrap().out, plain);
        }
        assert!(aes.run("cbc", false, &[0; 16], &plain[..5]).is_none());
        assert!(aes.run("cbc", false, &[0; 5], &plain).is_none());
        assert_eq!(
            aes.run("ctr", false, &[0; 16], &plain[..5])
                .unwrap()
                .out
                .len(),
            5
        );
    }

    /// McGrew and Viega's test cases 4 and 6: the second has a long `iv`.
    #[test]
    fn galois_tags() {
        let aes = Aes::new(&bytes("feffe9928665731c6d6a8f9467308308")).unwrap();
        let also = bytes("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let plain = bytes(concat!(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72",
            "1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
        ));
        let long = concat!(
            "9313225df88406e555909c5aff5269aa6a7a9538534f7da1e4c303d2a318a728",
            "c3c0c95156809539fcf0e2429a6b525416aedbf5a0de6a57a637b39b",
        );
        for (iv, wanted) in [
            (
                "cafebabefacedbaddecaf888",
                "5bc94fbc3221a5db94fae95ae7121a47",
            ),
            (long, "619cc5aefffe0bfa462af43c1699d050"),
        ] {
            let iv = bytes(iv);
            let (start, _) = aes.gcm(&iv, &[], &[]);
            let first = u128::from_be_bytes(start).wrapping_add(1).to_be_bytes();
            let sealed = aes.run("ctr", false, &first, &plain).unwrap().out;
            assert_eq!(aes.gcm(&iv, &also, &sealed).1.to_vec(), bytes(wanted));
        }
    }
}

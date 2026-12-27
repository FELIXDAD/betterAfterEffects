//! What a release says of one of its packages, and BAE's signature under it: the file
//! `<package>.sig` beside the package. (`cargo xtask sign` writes them with this very file.)
//!
//! The signature is under the product and the version, too: an old package that was signed
//! once cannot be passed off as a new one, nor another product's as BAE.

use std::io::{self, Read};
use std::path::Path;

use ed25519_compact::{PublicKey, Signature};
use sha2::{Digest as _, Sha256};

const FIRST_LINE: &str = "BAE package 1";

/// Everything but the signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// `BAE`, `BAE-CLI`.
    pub product: String,
    pub version: String,
    /// The package's file name.
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

impl Statement {
    fn text(&self) -> String {
        format!(
            "{FIRST_LINE}\nproduct {}\nversion {}\nfile {}\nsize {}\nsha256 {}\n",
            self.product, self.version, self.file, self.size, self.sha256
        )
    }

    /// The statement in `signed`, if one of `keys` signed it.
    pub fn read(signed: &str, keys: &[[u8; 32]]) -> Option<Self> {
        let (text, signature) = signed.split_once("ed25519 ")?;
        let signature: [u8; 64] = from_hex(signature.trim())?.try_into().ok()?;
        let signature = Signature::new(signature);
        let good = |key: &[u8; 32]| PublicKey::new(*key).verify(text, &signature).is_ok();
        if !keys.iter().any(good) {
            return None;
        }
        let mut lines = text.lines();
        (lines.next()? == FIRST_LINE).then_some(())?;
        let mut value = |name: &str| {
            let line = lines.next()?.strip_prefix(name)?;
            Some(line.strip_prefix(' ')?.to_owned())
        };
        let statement = Statement {
            product: value("product")?,
            version: value("version")?,
            file: value("file")?,
            size: value("size")?.parse().ok()?,
            sha256: value("sha256")?,
        };
        // (Nothing in it that was not read.)
        (statement.text() == text).then_some(statement)
    }

    /// Whether `file` is what was signed. (Its name and what it is for are the caller's to
    /// compare: a signature for something else is a good one, too.)
    #[allow(dead_code)] // (xtask signs only.)
    pub fn is_of(&self, file: &Path) -> io::Result<bool> {
        Ok(measure(file)? == (self.size, self.sha256.clone()))
    }

    /// The contents of the `.sig` file.
    #[allow(dead_code)] // (xtask and the tests sign, BAE does not.)
    pub fn sign(&self, seed: [u8; 32]) -> String {
        let keys = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed));
        let text = self.text();
        let signature = keys.sk.sign(&text, None);
        format!("{text}ed25519 {}\n", to_hex(&*signature))
    }
}

/// The key that goes into the program, of the one that signs.
#[allow(dead_code)]
pub fn public_key(seed: [u8; 32]) -> [u8; 32] {
    *ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed)).pk
}

/// Length and SHA-256 of a file.
pub fn measure(file: &Path) -> io::Result<(u64, String)> {
    let mut file = std::fs::File::open(file)?;
    let (mut hasher, mut length) = (Sha256::new(), 0);
    let mut part = vec![0; 1 << 18];
    loop {
        let n = file.read(&mut part)?;
        if n == 0 {
            return Ok((length, to_hex(&hasher.finalize())));
        }
        hasher.update(&part[..n]);
        length += n as u64;
    }
}

pub fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u32>> = text.chars().map(|c| c.to_digit(16)).collect();
    let digits = digits.filter(|d| d.len() % 2 == 0)?;
    Some(digits.chunks(2).map(|d| (d[0] * 16 + d[1]) as u8).collect())
}

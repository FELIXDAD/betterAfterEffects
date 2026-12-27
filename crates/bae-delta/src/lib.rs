//! A new version out of the installed one and what differs. Between two versions of BAE four
//! files of 700 are others, and most of those four is the same, too: that is 3 MB instead of 28.
//!
//! A delta is a zip: [`LIST`] says of every file of the new version whether it is the same, is
//! made from the old one with a patch, or is in the zip as it is, and what its SHA-256 has to
//! be. Whatever comes of it is compared with that, file by file: it is the new version to the
//! byte, or nothing.

#[cfg(feature = "make")]
mod make;
#[cfg(feature = "make")]
pub use make::make;

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// The name of the list in the zip.
pub const LIST: &str = "delta.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delta {
    pub from: String,
    pub to: String,
    pub files: Vec<Entry>,
}

/// A file of the new version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// From the installation's folder on, with `/`.
    pub path: String,
    pub how: How,
    pub sha256: String,
    pub size: u64,
    /// A program (macOS, Linux).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub runs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The installed one.
    Same,
    /// The installed one with `patch/<path>` ([`apply`]).
    Patch,
    /// `new/<path>`.
    New,
}

/// Reads one file of the zip: its name, and who takes it.
pub type Open<'a> =
    dyn FnMut(&str, &mut dyn FnMut(&mut dyn Read) -> io::Result<()>) -> io::Result<()> + 'a;

fn bad(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

/// Makes version `to` of what is installed in `base`, which has to be `from`, in the folder
/// `out`, which has nothing yet. `go_on` is asked before every file: an error ends it. After an
/// error `out` may hold a part.
pub fn build(
    open: &mut Open<'_>,
    (from, to): (&str, &str),
    base: &Path,
    out: &Path,
    go_on: &dyn Fn() -> io::Result<()>,
) -> io::Result<Delta> {
    let mut list = Vec::new();
    open(LIST, &mut |file| {
        file.take(16 << 20).read_to_end(&mut list).map(drop)
    })?;
    let delta: Delta = serde_json::from_slice(&list)?;
    if (delta.from.as_str(), delta.to.as_str()) != (from, to) {
        return Err(bad(format!("it is from {} to {}", delta.from, delta.to)));
    }
    for entry in &delta.files {
        go_on()?;
        let path = plain(&entry.path).ok_or_else(|| bad(format!("a file {}", entry.path)))?;
        let (installed, new) = (base.join(&path), out.join(&path));
        std::fs::create_dir_all(new.parent().unwrap_or(out))?;
        let mut to = Checked {
            file: File::create_new(&new)?,
            hash: Sha256::new(),
            left: entry.size,
        };
        match entry.how {
            How::Same => {
                io::copy(&mut File::open(installed)?, &mut to)?;
            }
            How::New => open(&format!("new/{}", entry.path), &mut |file| {
                io::copy(file, &mut to).map(drop)
            })?,
            How::Patch => {
                let old = std::fs::read(installed)?;
                open(&format!("patch/{}", entry.path), &mut |file| {
                    apply(&old, file, &mut to)
                })?;
            }
        }
        to.done(&entry.sha256)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", entry.path)))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = if entry.runs { 0o755 } else { 0o644 };
            std::fs::set_permissions(&new, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(delta)
}

/// A name in the list: names only, nothing that leads out of the folder.
fn plain(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let fine =
        !name.contains([':', '\\']) && path.components().all(|c| matches!(c, Component::Normal(_)));
    (fine && !name.is_empty() && path.is_relative()).then(|| path.to_owned())
}

/// A file as it is written: no longer than it may be, and what it comes to.
struct Checked {
    file: File,
    hash: Sha256,
    left: u64,
}

impl Write for Checked {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.left = (self.left.checked_sub(written as u64)).ok_or_else(|| bad("too long"))?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Checked {
    fn done(self, sha256: &str) -> io::Result<()> {
        let is: String = (self.hash.finalize().iter())
            .map(|b| format!("{b:02x}"))
            .collect();
        if self.left != 0 || is != sha256 {
            return Err(bad("it did not become the new one"));
        }
        // (A power cut later must not find it empty.)
        self.file.sync_all()
    }
}

/// `old` with `patch`, as bsdiff has it: pieces of three numbers (how many bytes to add to those
/// of the old file, how many new ones follow, how far to go on in the old file) and those bytes.
pub fn apply(old: &[u8], patch: &mut dyn Read, to: &mut dyn Write) -> io::Result<()> {
    let mut at = 0_i64;
    let mut buffer = vec![0_u8; 1 << 16];
    loop {
        let mut numbers = [0_u8; 24];
        // (The end is between two pieces.)
        match patch.read(&mut numbers[..1])? {
            0 => return Ok(()),
            _ => patch.read_exact(&mut numbers[1..])?,
        }
        let number = |i: usize| -> io::Result<i64> {
            let raw = u64::from_le_bytes(numbers[i * 8..][..8].try_into().unwrap_or_default());
            let size = (raw & !(1 << 63)) as i64;
            Ok(if raw >> 63 == 1 { -size } else { size })
        };
        let (add, new, on) = (number(0)?, number(1)?, number(2)?);
        let (Ok(mut add), Ok(new)) = (usize::try_from(add), u64::try_from(new)) else {
            return Err(bad("a patch of negative length"));
        };
        while add > 0 {
            let part = add.min(buffer.len());
            let bytes = &mut buffer[..part];
            patch.read_exact(bytes)?;
            let from = usize::try_from(at).ok();
            let from = from.and_then(|from| old.get(from..from.checked_add(part)?));
            let from = from.ok_or_else(|| bad("a patch for another file"))?;
            for (byte, old) in bytes.iter_mut().zip(from) {
                *byte = byte.wrapping_add(*old);
            }
            to.write_all(bytes)?;
            (at, add) = (at + part as i64, add - part);
        }
        if io::copy(&mut patch.take(new), to)? != new {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        at = at
            .checked_add(on)
            .ok_or_else(|| bad("a patch for another file"))?;
    }
}

#[cfg(all(test, feature = "make"))]
mod tests {
    use super::*;

    fn noise(seed: u64, count: usize) -> Vec<u8> {
        let mut x = seed | 1;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        };
        (0..count).map(|_| next()).collect()
    }

    struct Versions(tempfile::TempDir);

    impl Versions {
        /// A program that moved a little inside, a file that is the same, one that is new, one
        /// that is gone, one that became empty.
        fn new() -> Self {
            let it = Versions(tempfile::tempdir().unwrap());
            let old = noise(1, 300_000);
            let mut new = [&old[..100_000], &noise(2, 700), &old[100_000..250_000]].concat();
            (0..new.len()).step_by(997).for_each(|i| new[i] ^= 5);
            let same = noise(3, 9000);
            it.put(
                "old",
                &[
                    ("bae", &old),
                    ("a/same.bin", &same),
                    ("gone.txt", b"x"),
                    ("e", b"y"),
                ],
            );
            it.put(
                "new",
                &[
                    ("bae", &new),
                    ("a/same.bin", &same),
                    ("b/new.txt", b"new"),
                    ("e", b""),
                ],
            );
            it
        }

        fn put(&self, folder: &str, files: &[(&str, &[u8])]) {
            for (name, bytes) in files {
                let to = self.at(folder).join(name);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::write(to, bytes).unwrap();
            }
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn build(&self, delta: &str, out: &str) -> io::Result<Delta> {
            let mut zip = ::zip::ZipArchive::new(File::open(self.at(delta))?).unwrap();
            let mut open = |name: &str, take: &mut dyn FnMut(&mut dyn Read) -> io::Result<()>| {
                take(&mut zip.by_name(name).map_err(io::Error::other)?)
            };
            let versions = ("0.2.7", "0.2.8");
            build(&mut open, versions, &self.at("old"), &self.at(out), &|| {
                Ok(())
            })
        }
    }

    #[test]
    fn the_new_version_comes_of_the_old_one_to_the_byte() {
        let v = Versions::new();
        let versions = (("0.2.7", &*v.at("old")), ("0.2.8", &*v.at("new")));
        let delta = make(versions.0, versions.1, &v.at("d.zip")).unwrap();
        let how = |path: &str| delta.files.iter().find(|f| f.path == path).map(|f| f.how);
        assert_eq!(how("bae"), Some(How::Patch));
        assert_eq!(how("a/same.bin"), Some(How::Same));
        assert_eq!(how("b/new.txt"), Some(How::New));
        assert_eq!(how("gone.txt"), None);
        let size = std::fs::metadata(v.at("d.zip")).unwrap().len();
        assert!(size < 20_000, "{size}: hardly a tenth of the program");
        assert_eq!(v.build("d.zip", "out").unwrap(), delta);
        for file in &delta.files {
            let read = |folder: &str| std::fs::read(v.at(folder).join(&file.path)).unwrap();
            assert!(read("out") == read("new"), "{}", file.path);
        }
        assert!(!v.at("out").join("gone.txt").exists());
    }

    #[test]
    fn nothing_comes_of_a_changed_installation_or_a_false_delta() {
        let v = Versions::new();
        let make = |from: &str, to: &str, out: &str| {
            make((from, &v.at("old")), (to, &v.at("new")), &v.at(out)).unwrap()
        };
        make("0.2.7", "0.2.8", "d.zip");
        make("0.2.6", "0.2.8", "other.zip");
        let other = v.build("other.zip", "1").unwrap_err().to_string();
        assert!(other.contains("from 0.2.6"), "{other}");
        // The user changed a file, or it is gone.
        v.put("old", &[("a/same.bin", b"mine")]);
        let changed = v.build("d.zip", "2").unwrap_err().to_string();
        assert!(changed.contains("a/same.bin"), "{changed}");
        std::fs::remove_file(v.at("old/bae")).unwrap();
        assert!(v.build("d.zip", "3").is_err());
        // (No name leads out of the folder.)
        for name in ["../x", "/x", "a/../x", "C:x", r"a\x", ""] {
            assert!(plain(name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_broken_patch_ends_with_an_error() {
        let piece = |add: i64, new: i64, on: i64| {
            let number = |n: i64| (n.unsigned_abs() | u64::from(n < 0) << 63).to_le_bytes();
            [number(add), number(new), number(on)].concat()
        };
        let old = b"0123456789";
        let run = |patch: Vec<u8>| {
            let mut out = Vec::new();
            apply(old, &mut &patch[..], &mut out).map(|()| out)
        };
        let good = [
            piece(2, 1, 6),
            vec![0, 1],
            b"x".to_vec(),
            piece(2, 0, -10),
            vec![0, 0],
        ];
        assert_eq!(run(good.concat()).unwrap(), b"02x89");
        assert_eq!(run(Vec::new()).unwrap(), b"");
        for bad in [
            piece(2, 0, 0),
            [piece(11, 0, 0), vec![0; 11]].concat(),
            [piece(0, 0, -5), piece(1, 0, 0), vec![0]].concat(),
            piece(-1, 0, 0),
            piece(0, 4, 0),
            piece(0, 0, 0)[..20].to_vec(),
            [piece(0, 0, i64::MAX), piece(0, 0, i64::MAX)].concat(),
        ] {
            assert!(run(bad.clone()).is_err(), "{bad:?}");
        }
    }
}

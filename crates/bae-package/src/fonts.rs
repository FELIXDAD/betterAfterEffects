//! Font packaging ([`FontPolicy::Embed`](crate::FontPolicy::Embed),
//! ARCHITECTURE §16): the files of the fonts text layers use go into the
//! package's `fonts/` folder when their license allows it, and a package's own
//! fonts are used before installed ones when it is opened (the application
//! registers [`OpenedProject::font_data`](crate::OpenedProject::font_data)).
//!
//! Finding an installed font's file needs the system's font list, which this
//! crate must not depend on: the application installs a [`FontFinder`]. Fonts
//! already in the package the project was opened from are found here, by the
//! PostScript names in their `name` tables, and win over installed ones.
//!
//! The license is read from the font itself (OpenType `OS/2.fsType`, as PDF
//! writers do): installable and editable fonts are packed; restricted,
//! preview & print and bitmap-only fonts are not. Fonts of the operating
//! system (macOS `/System/Library`, Windows `%WINDIR%\Fonts`, Linux
//! `/usr/share/fonts`) are not packed either: the system's license covers that
//! system only.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Folder of the packed fonts in a package.
pub const FONTS_DIR: &str = "fonts/";

/// An installed font's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    pub path: PathBuf,
    /// The face in a font collection (`.ttc`); 0 otherwise.
    pub index: u32,
}

/// Finds the files of installed fonts.
pub trait FontFinder: Send + Sync + std::fmt::Debug {
    /// The file of the font with this PostScript name (as text layers store
    /// it) or family name; `None` when it is not installed.
    fn find(&self, name: &str) -> Option<FontFile>;

    /// The PostScript name the font file `font`, one a package has, gives the
    /// face that `name` stands for: an instance of a variable font, a family.
    fn face_in(&self, font: Vec<u8>, name: &str) -> Option<String> {
        let _ = (font, name);
        None
    }
}

static INSTALLED: RwLock<Option<Arc<dyn FontFinder>>> = RwLock::new(None);

/// Make `finder` the one packing uses when the source names none.
pub fn install_font_finder(finder: Arc<dyn FontFinder>) {
    *INSTALLED.write().unwrap() = Some(finder);
}

/// The installed finder, if any.
pub fn installed_font_finder() -> Option<Arc<dyn FontFinder>> {
    INSTALLED.read().unwrap().clone()
}

/// What a font's license allows (`OS/2.fsType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Embedding {
    /// May be embedded and installed by the receiver.
    Installable,
    /// May be embedded for viewing and editing.
    Editable,
    /// May be embedded for viewing and printing only.
    PreviewPrint,
    /// Must not be embedded.
    Restricted,
    /// Only its bitmaps may be embedded.
    BitmapOnly,
}

impl Embedding {
    /// From `OS/2.fsType`; the least restrictive permission set wins.
    pub fn from_fs_type(fs_type: u16) -> Self {
        if fs_type & 0x0200 != 0 {
            Embedding::BitmapOnly
        } else if fs_type & 0x000e == 0 {
            Embedding::Installable
        } else if fs_type & 0x0008 != 0 {
            Embedding::Editable
        } else if fs_type & 0x0004 != 0 {
            Embedding::PreviewPrint
        } else {
            Embedding::Restricted
        }
    }

    /// Whether the font may go into a package someone else edits.
    pub fn allows_packing(self) -> bool {
        matches!(self, Embedding::Installable | Embedding::Editable)
    }
}

/// A font file of the operating system.
pub fn is_system_font(path: &Path) -> bool {
    let p = path.to_string_lossy().replace('\\', "/").to_lowercase();
    if p.starts_with("/system/library/") || p.starts_with("/usr/share/fonts/") {
        return true;
    }
    std::env::var("WINDIR").is_ok_and(|windir| {
        let fonts = format!("{}/fonts/", windir.replace('\\', "/").to_lowercase());
        p.starts_with(&fonts)
    })
}

/// The table directory of face `index`: tag → (offset, length).
fn tables(r: &mut (impl Read + Seek), index: u32) -> Option<Vec<([u8; 4], u32, u32)>> {
    let mut tag = [0u8; 4];
    r.seek(SeekFrom::Start(0)).ok()?;
    r.read_exact(&mut tag).ok()?;
    let base = if &tag == b"ttcf" {
        let mut head = [0u8; 8];
        r.read_exact(&mut head).ok()?;
        let count = u32::from_be_bytes(head[4..8].try_into().ok()?);
        if index >= count {
            return None;
        }
        r.seek(SeekFrom::Start(12 + 4 * u64::from(index))).ok()?;
        let mut offset = [0u8; 4];
        r.read_exact(&mut offset).ok()?;
        u64::from(u32::from_be_bytes(offset))
    } else {
        0
    };
    r.seek(SeekFrom::Start(base + 4)).ok()?;
    let mut count = [0u8; 2];
    r.read_exact(&mut count).ok()?;
    let count = usize::from(u16::from_be_bytes(count)).min(1024);
    r.seek(SeekFrom::Start(base + 12)).ok()?;
    let mut dir = vec![0u8; count * 16];
    r.read_exact(&mut dir).ok()?;
    Some(
        dir.as_chunks::<16>()
            .0
            .iter()
            .map(|e| {
                let be = |i: usize| u32::from_be_bytes([e[i], e[i + 1], e[i + 2], e[i + 3]]);
                ([e[0], e[1], e[2], e[3]], be(8), be(12))
            })
            .collect(),
    )
}

fn table(r: &mut (impl Read + Seek), index: u32, tag: &[u8; 4], max: u32) -> Option<Vec<u8>> {
    let (_, offset, len) = tables(r, index)?.into_iter().find(|(t, ..)| t == tag)?;
    r.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    let mut data = vec![0u8; len.min(max) as usize];
    r.read_exact(&mut data).ok()?;
    Some(data)
}

/// The embedding permission of face `index`; `None` when the font cannot be
/// read (no `OS/2` table: old Mac fonts, which are then not packed).
pub fn embedding(r: &mut (impl Read + Seek), index: u32) -> Option<Embedding> {
    let os2 = table(r, index, b"OS/2", 10)?;
    let fs_type = u16::from_be_bytes(os2.get(8..10)?.try_into().ok()?);
    Some(Embedding::from_fs_type(fs_type))
}

/// The PostScript names (`name` ID 6) of every face in a font file.
pub fn postscript_names(r: &mut (impl Read + Seek)) -> Vec<String> {
    let mut tag = [0u8; 4];
    let faces = if r.seek(SeekFrom::Start(0)).is_ok()
        && r.read_exact(&mut tag).is_ok()
        && &tag == b"ttcf"
    {
        let mut head = [0u8; 8];
        if r.read_exact(&mut head).is_err() {
            return Vec::new();
        }
        u32::from_be_bytes([head[4], head[5], head[6], head[7]]).min(256)
    } else {
        1
    };
    (0..faces)
        .filter_map(|i| table(r, i, b"name", 1 << 20).and_then(|t| postscript_name(&t)))
        .collect()
}

/// Name ID 6 of a `name` table: Unicode or Windows (UTF-16BE) first, then
/// Macintosh (ASCII for PostScript names).
fn postscript_name(name: &[u8]) -> Option<String> {
    let u16_at = |i: usize| Some(u16::from_be_bytes(name.get(i..i + 2)?.try_into().ok()?));
    let count = usize::from(u16_at(2)?);
    let strings = usize::from(u16_at(4)?);
    let mut mac = None;
    for i in 0..count {
        let r = 6 + i * 12;
        let (platform, id) = (u16_at(r)?, u16_at(r + 6)?);
        if id != 6 {
            continue;
        }
        let (len, off) = (usize::from(u16_at(r + 8)?), usize::from(u16_at(r + 10)?));
        let bytes = name.get(strings + off..strings + off + len)?;
        match platform {
            0 | 3 => {
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_be_bytes(c))
                    .collect();
                let s = String::from_utf16_lossy(&units);
                if !s.is_empty() {
                    return Some(s);
                }
            }
            1 if mac.is_none() => {
                mac = Some(bytes.iter().map(|&b| char::from(b)).collect::<String>());
            }
            _ => {}
        }
    }
    mac.filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fs_type_permissions() {
        assert_eq!(Embedding::from_fs_type(0), Embedding::Installable);
        assert_eq!(Embedding::from_fs_type(0x0002), Embedding::Restricted);
        assert_eq!(Embedding::from_fs_type(0x0004), Embedding::PreviewPrint);
        assert_eq!(Embedding::from_fs_type(0x0008), Embedding::Editable);
        // The least restrictive bit wins.
        assert_eq!(Embedding::from_fs_type(0x000c), Embedding::Editable);
        assert_eq!(Embedding::from_fs_type(0x0208), Embedding::BitmapOnly);
        assert!(Embedding::Editable.allows_packing());
        assert!(!Embedding::PreviewPrint.allows_packing());
    }

    #[test]
    fn system_fonts_are_recognized() {
        assert!(is_system_font(Path::new(
            "/System/Library/Fonts/PingFang.ttc"
        )));
        assert!(!is_system_font(Path::new("/Library/Fonts/Brand.otf")));
        assert!(!is_system_font(Path::new(
            "/Users/me/Library/Fonts/Brand.otf"
        )));
    }

    /// A minimal sfnt with an `OS/2` table (fsType) and a `name` table
    /// (PostScript name, Windows platform).
    pub(crate) fn font(postscript: &str, fs_type: u16) -> Vec<u8> {
        let utf16: Vec<u8> = postscript
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        let mut name = Vec::new();
        for v in [0u16, 1, 18, 3, 1, 0x409, 6, utf16.len() as u16, 0] {
            name.extend(v.to_be_bytes());
        }
        name.extend(&utf16);
        let mut os2 = vec![0u8; 78];
        os2[8..10].copy_from_slice(&fs_type.to_be_bytes());
        let header = 12 + 2 * 16;
        let mut out = Vec::new();
        out.extend(0x0001_0000u32.to_be_bytes());
        out.extend(2u16.to_be_bytes());
        out.extend([0u8; 6]);
        let os2_at = header as u32;
        let name_at = os2_at + os2.len() as u32;
        for (tag, at, len) in [
            (b"OS/2", os2_at, os2.len() as u32),
            (b"name", name_at, name.len() as u32),
        ] {
            out.extend(tag);
            out.extend(0u32.to_be_bytes());
            out.extend(at.to_be_bytes());
            out.extend(len.to_be_bytes());
        }
        out.extend(os2);
        out.extend(name);
        out
    }

    #[test]
    fn reads_fs_type_and_postscript_name() {
        let data = font("Brand-Bold", 0x0008);
        let mut r = std::io::Cursor::new(&data);
        assert_eq!(embedding(&mut r, 0), Some(Embedding::Editable));
        assert_eq!(postscript_names(&mut r), ["Brand-Bold"]);
        let restricted = font("Locked-Regular", 0x0002);
        let mut r = std::io::Cursor::new(&restricted);
        assert_eq!(embedding(&mut r, 0), Some(Embedding::Restricted));
        assert_eq!(embedding(&mut std::io::Cursor::new(b"junk"), 0), None);
    }
}

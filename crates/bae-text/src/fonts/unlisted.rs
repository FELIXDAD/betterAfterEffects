//! Font files the system does not list. On Windows a font that was only copied into the folder of
//! the user's fonts, and never registered, is unknown to DirectWrite; After Effects uses it all the
//! same. The folders of [`FOLDERS`] are looked through on every system.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use fontique::{Collection, CollectionOptions, FamilyInfo, SourceCache, SourceKind};
use rustc_hash::{FxHashMap, FxHashSet};
use skrifa::{MetadataProvider, string::StringId};

use super::{postscript_name, usable};

/// The environment variable that names folders with more fonts, separated as in `PATH`: by `;` on
/// Windows, by `:` elsewhere.
pub const FOLDERS: &str = "BAE_FONTS";

/// How deep the fonts can be in those folders.
const DEEPEST: u32 = 8;

/// A scan of the system's fonts with the ones it does not list.
pub(super) struct Whole {
    pub collection: Collection,
    /// The added families by their names in other languages, in lower case.
    pub other_names: FxHashMap<String, String>,
}

struct Face {
    family: String,
    other_names: Vec<String>,
    postscript_name: String,
}

struct File {
    path: PathBuf,
    faces: Vec<Face>,
}

/// `listed` and the fonts that are not in it; `None`: there are none.
pub(super) fn whole(listed: &Collection) -> Option<Whole> {
    with(listed, &files())
}

fn files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    #[cfg(windows)]
    {
        let registered = registry::files();
        for folder in registry::folders() {
            fonts_in(&folder, 0, &mut files);
        }
        files.retain(|f| !registered.contains(&registry::key(f)));
    }
    if let Some(folders) = std::env::var_os(FOLDERS) {
        let folders = std::env::split_paths(&folders);
        for folder in folders.filter(|f| !f.as_os_str().is_empty()) {
            fonts_in(&folder, DEEPEST, &mut files);
        }
    }
    let mut seen = FxHashSet::default();
    files.retain(|f| seen.insert(f.canonicalize().unwrap_or_else(|_| f.clone())));
    files
}

/// Adds the font files in `folder`, in the order of their names.
fn fonts_in(folder: &Path, deeper: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let kind = path.extension().map(std::ffi::OsStr::to_ascii_lowercase);
        let font = kind.is_some_and(|k| ["ttf", "otf", "ttc", "otc"].iter().any(|f| k == *f));
        if path.is_dir() {
            if deeper > 0 {
                fonts_in(&path, deeper - 1, out);
            }
        } else if font {
            out.push(path);
        }
    }
}

fn nothing() -> Collection {
    Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    })
}

/// The names in the font file at `path`; nothing else of it is read. `None`: it is no font.
fn read(path: &Path) -> Option<File> {
    let mut alone = nothing();
    alone.load_fonts_from_paths([path]);
    let families: Vec<String> = alone.family_names().map(str::to_owned).collect();
    let mut cache = SourceCache::default();
    let mut faces = Vec::new();
    for family in families {
        for font in alone.family_by_name(&family)?.fonts() {
            let data = font.load(Some(&mut cache))?;
            if !usable(data.as_ref()) {
                return None;
            }
            let Some(name) = postscript_name(data.as_ref(), font.index()) else {
                continue;
            };
            let file = skrifa::FontRef::from_index(data.as_ref(), font.index()).ok()?;
            let named = |id| {
                let names = file.localized_strings(id).map(|s| s.chars().collect());
                names.filter(|n| *n != family).collect::<Vec<String>>()
            };
            let mut other_names = named(StringId::TYPOGRAPHIC_FAMILY_NAME);
            if (file.localized_strings(StringId::TYPOGRAPHIC_FAMILY_NAME))
                .next()
                .is_none()
            {
                other_names = named(StringId::FAMILY_NAME);
            }
            faces.push(Face {
                family: family.clone(),
                other_names,
                postscript_name: name,
            });
        }
    }
    (!faces.is_empty()).then(|| File {
        path: path.to_owned(),
        faces,
    })
}

/// [`read`] of each, on some threads: a disk that has not read them yet takes its time.
fn read_all(paths: &[PathBuf]) -> Vec<File> {
    let next = AtomicUsize::new(0);
    let some = || {
        let mut files = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(path) = paths.get(i) else {
                return files;
            };
            files.extend(read(path).map(|f| (i, f)));
        }
    };
    let mut files: Vec<(usize, File)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..paths.len().min(8)).map(|_| scope.spawn(some)).collect();
        let done = threads.into_iter().filter_map(|t| t.join().ok());
        done.flatten().collect()
    });
    files.sort_by_key(|(i, _)| *i);
    files.into_iter().map(|(_, f)| f).collect()
}

/// `listed` with the fonts in `files` that it does not have. Of two with one PostScript name, the
/// listed one stays, or the first.
fn with(listed: &Collection, files: &[PathBuf]) -> Option<Whole> {
    let mut listed = listed.clone();
    let mut names: FxHashMap<String, FxHashSet<String>> = FxHashMap::default();
    let mut added = Vec::new();
    for file in read_all(files) {
        let mut new = false;
        for face in &file.faces {
            let known = names.entry(face.family.clone()).or_insert_with(|| {
                let family = listed.family_by_name(&face.family);
                family.as_ref().map(postscript_names).unwrap_or_default()
            });
            new |= known.insert(face.postscript_name.clone());
        }
        if new {
            added.push(file);
        }
    }
    loop {
        if added.is_empty() {
            return None;
        }
        // An added family takes the place of the listed one with its name, so the listed fonts of
        // that family are added before it, and those of the families these files have, too.
        let mut families: VecDeque<String> = (added
            .iter()
            .flat_map(|f| &f.faces)
            .map(|f| f.family.clone()))
        .collect();
        let mut replaced: Vec<(String, FamilyInfo)> = Vec::new();
        let mut along: Vec<PathBuf> = Vec::new();
        while let Some(family) = families.pop_front() {
            if replaced.iter().any(|(name, _)| *name == family) {
                continue;
            }
            let Some(info) = listed.family_by_name(&family) else {
                continue;
            };
            for font in info.fonts() {
                if let SourceKind::Path(path) = font.source().kind()
                    && !along.iter().any(|p| **p == **path)
                {
                    along.push(path.to_path_buf());
                    let mut file = nothing();
                    file.load_fonts_from_paths([&**path]);
                    families.extend(file.family_names().map(str::to_owned));
                }
            }
            replaced.push((family, info));
        }
        let mut all = listed.clone();
        all.load_fonts_from_paths(along.iter().chain(added.iter().map(|f| &f.path)));
        // (A file can call its family by another name than the system does.)
        let lost = replaced.iter().find(|(family, info)| {
            let now = all.family_by_name(family);
            let has = |font: &fontique::FontInfo| {
                let fonts = now.iter().flat_map(FamilyInfo::fonts);
                fonts.into_iter().any(|f| place(f) == place(font))
            };
            !info.fonts().iter().all(has)
        });
        let Some((lost, _)) = lost else {
            let other = added.iter().flat_map(|f| &f.faces).flat_map(|face| {
                let names = face.other_names.iter().map(|n| n.to_lowercase());
                names.map(|n| (n, face.family.clone()))
            });
            return Some(Whole {
                other_names: other.collect(),
                collection: all,
            });
        };
        eprintln!("bae-text: a font file is not used, its family {lost} would lose others");
        let before = added.len();
        added.retain(|f| f.faces.iter().all(|face| face.family != *lost));
        if added.len() == before {
            return None;
        }
    }
}

/// Where `font` is: its file, and its index there.
fn place(font: &fontique::FontInfo) -> Option<(PathBuf, u32)> {
    match font.source().kind() {
        SourceKind::Path(path) => Some((path.to_path_buf(), font.index())),
        SourceKind::Memory(_) => None,
    }
}

fn postscript_names(family: &FamilyInfo) -> FxHashSet<String> {
    let mut cache = SourceCache::default();
    (family.fonts().iter())
        .filter_map(|font| {
            let data = font.load(Some(&mut cache))?;
            postscript_name(data.as_ref(), font.index())
        })
        .collect()
}

#[cfg(windows)]
mod registry {
    //! The fonts that are registered, which are those DirectWrite lists.

    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};

    use rustc_hash::FxHashSet;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumValueW,
        RegOpenKeyExW,
    };

    fn windows() -> PathBuf {
        let folder = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        PathBuf::from(folder).join("Fonts")
    }

    /// Where fonts are installed: for the user, for everybody.
    pub fn folders() -> Vec<PathBuf> {
        let user = std::env::var_os("LOCALAPPDATA");
        let user = user.map(|f| PathBuf::from(f).join("Microsoft\\Windows\\Fonts"));
        user.into_iter().chain([windows()]).collect()
    }

    /// A path as it is compared.
    pub fn key(path: &Path) -> String {
        path.to_string_lossy().replace('/', "\\").to_lowercase()
    }

    pub fn files() -> FxHashSet<String> {
        let windows = windows();
        let all = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER].map(values);
        // (Only the name for those in Windows' folder.)
        let files = all.into_iter().flatten().map(|f| key(&windows.join(f)));
        files.collect()
    }

    fn values(root: HKEY) -> Vec<OsString> {
        let name: Vec<u16> = "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts\0"
            .encode_utf16()
            .collect();
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: `name` ends in a NUL and lives through the call.
        if unsafe { RegOpenKeyExW(root, name.as_ptr(), 0, KEY_READ, &mut key) } != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut out = Vec::new();
        let (mut name, mut data) = (vec![0_u16; 16_384], vec![0_u16; 4096]);
        for i in 0.. {
            let (mut name_length, mut bytes) = (name.len() as u32, 2 * data.len() as u32);
            let mut kind = 0;
            // SAFETY: the lengths are those of the buffers, which live through the call.
            let result = unsafe {
                RegEnumValueW(
                    key,
                    i,
                    name.as_mut_ptr(),
                    &mut name_length,
                    std::ptr::null(),
                    &mut kind,
                    data.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            match result {
                ERROR_SUCCESS if kind == REG_SZ => {
                    let text = &data[..(bytes as usize / 2).min(data.len())];
                    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
                    out.push(OsString::from_wide(&text[..end]));
                }
                // (One that is longer than any path is none.)
                ERROR_SUCCESS | windows_sys::Win32::Foundation::ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        // SAFETY: opened above, and not used after this.
        unsafe { RegCloseKey(key) };
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FontMatch, FontSystem};
    use super::*;

    /// The file of the installed font `name`, with one text in it replaced by another as long.
    fn changed(fonts: &mut FontSystem, name: &str, from: &str, to: &str) -> Vec<u8> {
        let (path, _) = fonts.font_file(name).unwrap();
        let mut data = std::fs::read(path).unwrap();
        let wide = |s: &str| s.bytes().flat_map(|b| [0, b]).collect::<Vec<u8>>();
        for (from, to) in [
            (from.into(), to.as_bytes().to_vec()),
            (wide(from), wide(to)),
        ] {
            let from: Vec<u8> = from;
            for at in 0..data.len() - from.len() {
                if data[at..].starts_with(&from) {
                    data[at..at + to.len()].copy_from_slice(&to);
                }
            }
        }
        data
    }

    /// Fonts in a folder: one of a family that is not installed, one more of a family that is,
    /// installed ones, and what is no font.
    #[test]
    fn fonts_in_a_folder_are_found_beside_the_installed_ones() {
        let mut fonts = FontSystem::new();
        let arial = ["ArialMT", "Arial-BoldMT"].map(|n| fonts.resolve(n));
        if arial.contains(&FontMatch::Missing) {
            eprintln!("skipped: needs Arial");
            return;
        }
        let dir = std::env::temp_dir().join(format!("bae-unlisted-{}", std::process::id()));
        let deeper = dir.join("more/of them");
        std::fs::create_dir_all(&deeper).unwrap();
        let another = changed(&mut fonts, "ArialMT", "Arial", "Zrial");
        std::fs::write(deeper.join("another.TTF"), &another).unwrap();
        std::fs::write(dir.join("the same again.ttf"), &another).unwrap();
        let bolder = changed(&mut fonts, "Arial-BoldMT", "Arial-BoldMT", "Arial-BoldZZ");
        std::fs::write(dir.join("bolder.ttf"), bolder).unwrap();
        let installed = changed(&mut fonts, "ArialMT", "-", "-");
        std::fs::write(dir.join("installed.ttf"), &installed).unwrap();
        std::fs::write(dir.join("none.ttf"), b"not a font").unwrap();
        std::fs::write(dir.join("damaged.otf"), &installed[..2000]).unwrap();
        std::fs::write(dir.join("notes.txt"), &another).unwrap();

        let mut files = Vec::new();
        fonts_in(&dir, DEEPEST, &mut files);
        assert_eq!(files.len(), 6, "{files:?}");
        let listed = super::super::listed_fonts();
        let whole = with(&listed, &files).unwrap();
        let mut with_them = FontSystem::with_collection(whole.collection);
        for name in [
            "ZrialMT",
            "Zrial",
            "Arial-BoldZZ",
            "ArialMT",
            "Arial-BoldMT",
        ] {
            let found = with_them.resolve(name);
            assert!(matches!(found, FontMatch::Found(_)), "{name}: {found:?}");
        }
        let families = with_them.families();
        let count = |name: &str| families.iter().filter(|f| *f == name).count();
        assert_eq!((count("Zrial"), count("Arial")), (1, 1));
        assert_eq!(families.len(), fonts.families().len() + 1);
        // The installed fonts of the family are all still there, before the one more.
        let names = |fonts: &mut FontSystem, family| {
            let faces = fonts.faces(family).into_iter();
            faces.map(|f| f.postscript_name).collect::<Vec<_>>()
        };
        let before = names(&mut fonts, "Arial");
        let mut now = names(&mut with_them, "Arial");
        assert_eq!(now.pop().as_deref(), Some("Arial-BoldZZ"));
        assert_eq!(now.len(), before.len());
        assert!(before.iter().all(|n| now.contains(n)), "{before:?} {now:?}");
        assert_eq!(names(&mut with_them, "Zrial"), ["ZrialMT"]);
        // Nothing new: the scan stays as it is.
        assert!(with(&listed, &[dir.join("installed.ttf"), dir.join("none.ttf")]).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn families_go_by_their_names_in_other_languages_too() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts/mixed.ttc");
        let file = read(&fixture).unwrap();
        assert!(
            file.faces
                .iter()
                .all(|f| !f.other_names.contains(&f.family))
        );
    }
}

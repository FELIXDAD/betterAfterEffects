//! Plug-in files for tests: PiPL resources and `.plugin` bundles with them
//! (no code), for scanning and registering without a real plug-in.

use std::path::Path;

/// A PiPL as macOS stores it.
pub fn pipl_props(props: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(0u32.to_be_bytes());
    b.extend((props.len() as u32).to_be_bytes());
    for (key, data) in props {
        b.extend(b"8BIM");
        b.extend(*key);
        b.extend(0u32.to_be_bytes());
        b.extend((data.len() as u32).to_be_bytes());
        b.extend(data);
        b.extend(std::iter::repeat_n(0, (4 - data.len() % 4) % 4));
    }
    b
}

/// The same as Windows stores it, in a `PiPL` resource of the `.aex`.
pub fn pipl_props_windows(props: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let reversed = |code: &[u8; 4]| {
        let mut code = *code;
        code.reverse();
        code
    };
    let mut b = vec![1, 0];
    b.extend(0u32.to_le_bytes());
    b.extend((props.len() as u32).to_le_bytes());
    for (key, data) in props {
        b.extend(reversed(b"8BIM"));
        b.extend(reversed(key));
        b.extend(0u32.to_le_bytes());
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b.extend(std::iter::repeat_n(0, (4 - data.len() % 4) % 4));
    }
    b
}

/// `s` as a Pascal string (its length, then its bytes).
pub fn pascal_bytes(s: &str) -> Vec<u8> {
    let mut v = vec![s.len() as u8];
    v.extend(s.as_bytes());
    v
}

/// A Windows DLL that has nothing but `resources`: the name of each one's type, or its number
/// (`#16`), and its data.
pub fn dll(resources: &[(&str, Vec<u8>)]) -> Vec<u8> {
    fn put(b: &mut [u8], at: usize, value: usize) {
        b[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    const FOLDER: usize = 0x8000_0000;
    /// Where the resources are in memory, and in the file.
    const PLACE: (usize, usize) = (0x1000, 0x200);
    let named = (resources.iter()).filter(|(ty, _)| !ty.starts_with('#'));
    let mut rsrc = vec![0; 16 + 8 * resources.len()];
    let numbered = resources.len() - named.clone().count();
    put(&mut rsrc, 12, named.count() | numbered << 16);
    for (i, (ty, data)) in resources.iter().enumerate() {
        // The folder of the type, the one of its only resource (number 1), and where the data
        // of its only language is.
        let at = rsrc.len();
        let (language, leaf, name) = (at + 24, at + 48, at + 64);
        let mut b = vec![0; 64];
        put(&mut b, 12, 1 << 16);
        put(&mut b, 16, 1);
        put(&mut b, 20, FOLDER | language);
        put(&mut b, 24 + 12, 1 << 16);
        put(&mut b, 24 + 20, leaf);
        let number = ty.strip_prefix('#').map(|n| n.parse().unwrap());
        if number.is_none() {
            b.extend((ty.encode_utf16().count() as u16).to_le_bytes());
            b.extend(ty.encode_utf16().flat_map(u16::to_le_bytes));
            b.resize(b.len().next_multiple_of(4), 0);
        }
        let starts = PLACE.0 + at + b.len();
        put(&mut b, 48, starts);
        put(&mut b, 52, data.len());
        b.extend(data);
        b.resize(b.len().next_multiple_of(4), 0);
        put(&mut rsrc, 16 + 8 * i, number.unwrap_or(FOLDER | name));
        put(&mut rsrc, 20 + 8 * i, FOLDER | at);
        rsrc.extend(b);
    }
    // The headers: one section, and of the directories only the resources'.
    const PE: usize = 0x40;
    const OPTIONAL: usize = 240;
    let mut dll = vec![0; PLACE.1];
    dll[..2].copy_from_slice(b"MZ");
    put(&mut dll, 0x3c, PE);
    dll[PE..PE + 4].copy_from_slice(b"PE\0\0");
    put(&mut dll, PE + 6, 1);
    put(&mut dll, PE + 20, OPTIONAL);
    put(&mut dll, PE + 24, 0x20b);
    put(&mut dll, PE + 24 + 112 + 2 * 8, PLACE.0);
    let section = PE + 24 + OPTIONAL;
    for (at, value) in [
        (8, rsrc.len()),
        (12, PLACE.0),
        (16, rsrc.len()),
        (20, PLACE.1),
    ] {
        put(&mut dll, section + at, value);
    }
    dll.extend(rsrc);
    dll
}

/// The version resource (type `#16`) of a file that `company` made, as far as BAE reads it.
pub fn version_resource(company: &str) -> Vec<u8> {
    let text = format!("\0StringFileInfo\0040904B0\0CompanyName\0\0{company}\0FileVersion\0");
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A `.plugin` bundle at `dir` with one PiPL and an empty executable.
pub fn bundle(dir: &Path, pipl: &[u8]) {
    let stem = dir.file_stem().unwrap().to_str().unwrap();
    std::fs::create_dir_all(dir.join("Contents/Resources")).unwrap();
    std::fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
    std::fs::write(
        dir.join(format!("Contents/Resources/{stem}.rsrc")),
        rsrc(pipl),
    )
    .unwrap();
    std::fs::write(dir.join(format!("Contents/MacOS/{stem}")), b"").unwrap();
}

/// A classic resource file with one `PiPL` resource.
pub fn rsrc(pipl: &[u8]) -> Vec<u8> {
    let data_offset = 256usize;
    let data_len = 4 + pipl.len();
    let map_offset = data_offset + data_len;
    let mut f = vec![0u8; data_offset];
    f.extend((pipl.len() as u32).to_be_bytes());
    f.extend(pipl);
    let mut map = vec![0u8; 24];
    map.extend(28u16.to_be_bytes()); // type list offset
    map.extend(50u16.to_be_bytes()); // name list offset
    map.extend(0u16.to_be_bytes()); // one type
    map.extend(b"PiPL");
    map.extend(0u16.to_be_bytes()); // one resource
    map.extend(10u16.to_be_bytes()); // its list, from the type list
    map.extend(16000i16.to_be_bytes());
    map.extend(0xffffu16.to_be_bytes()); // no name
    map.extend(0u32.to_be_bytes()); // attributes and data offset 0
    map.extend(0u32.to_be_bytes());
    let map_len = map.len();
    f.extend(map);
    f[0..4].copy_from_slice(&(data_offset as u32).to_be_bytes());
    f[4..8].copy_from_slice(&(map_offset as u32).to_be_bytes());
    f[8..12].copy_from_slice(&(data_len as u32).to_be_bytes());
    f[12..16].copy_from_slice(&(map_len as u32).to_be_bytes());
    f
}

/// A `.plugin` bundle at `dir` with one effect, `match_name`, named
/// `name` in category `Test`, of version `version`.
pub fn effect_bundle(dir: &Path, match_name: &str, name: &str, version: u32) {
    bundle(
        dir,
        &pipl_props(&[
            (b"kind", b"eFKT".to_vec()),
            (b"name", pascal_bytes(name)),
            (b"catg", pascal_bytes("Test")),
            (b"mi64", pascal_bytes("EffectMain")),
            (b"ma64", pascal_bytes("EffectMain")),
            (b"eVER", (version << 19).to_be_bytes().to_vec()),
            (b"eMNA", pascal_bytes(match_name)),
        ]),
    );
}

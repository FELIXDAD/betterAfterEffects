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

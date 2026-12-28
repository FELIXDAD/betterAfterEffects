//! Plug-in files for tests: PiPL resources and `.plugin` bundles with them
//! (no code), for scanning and registering without a real plug-in; and small
//! `.aex` files that Windows loads ([`library`]).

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

/// An `.aex` for Windows with one effect like [`effect_bundle`]'s, which has nothing to set
/// and draws nothing. Before it starts Windows wants the libraries `needs`.
pub fn effect_aex(path: &Path, match_name: &str, name: &str, version: u32, needs: &[&str]) {
    let padded = |text: &str| {
        let mut text = pascal_bytes(text);
        text.resize(text.len().next_multiple_of(4), 0);
        text
    };
    let pipl = pipl_props_windows(&[
        (b"kind", b"TKFe".to_vec()),
        (b"name", padded(name)),
        (b"catg", padded("Test")),
        (b"8664", b"EffectMain\0\0".to_vec()),
        (b"eVER", (version << 19).to_le_bytes().to_vec()),
        (b"eMNA", padded(match_name)),
    ]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, library("EffectMain", needs, &pipl)).unwrap();
}

/// A library for 64-bit Windows with the function `exports`, which does nothing and says 0,
/// and a PiPL if it is not empty. To load it Windows wants the libraries `needs`, each with a
/// function called `needed`.
pub fn library(exports: &str, needs: &[&str], pipl: &[u8]) -> Vec<u8> {
    const AT: u32 = 0x1000;
    const HEADERS: usize = 0x200;
    // All is in one section, which begins with the code.
    let mut s: Vec<u8> = vec![0x31, 0xc0, 0xc3, 0xcc];
    fn put(s: &mut Vec<u8>, data: &[u8]) -> u32 {
        s.resize(s.len().next_multiple_of(8), 0);
        s.extend(data);
        AT + (s.len() - data.len()) as u32
    }
    let words = |words: &[u32]| {
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let zeroed = |text: &str| [text.as_bytes(), b"\0"].concat();

    let mut imports = Vec::new();
    for library in needs {
        let function = put(&mut s, &[&[0, 0][..], b"needed\0"].concat());
        let thunks = words(&[function, 0, 0, 0]);
        let (names, addresses) = (put(&mut s, &thunks), put(&mut s, &thunks));
        let library = put(&mut s, &zeroed(library));
        imports.extend(words(&[names, 0, 0, library, addresses]));
    }
    imports.extend([0; 20]);
    let imported = put(&mut s, &imports);

    let own = put(&mut s, &zeroed("test.dll"));
    let name = put(&mut s, &zeroed(exports));
    let (function, name) = (put(&mut s, &words(&[AT])), put(&mut s, &words(&[name])));
    let ordinal = put(&mut s, &[0, 0]);
    let table = words(&[0, 0, 0, own, 1, 1, 1, function, name, ordinal]);
    let exported = put(&mut s, &table);

    let data = put(&mut s, pipl);
    // Three directories with one entry each: of the kind, which has a name, the number, and
    // the language.
    const SUB: u32 = 0x8000_0000;
    let named = words(&[0, 0, 0, 1, SUB | 88, SUB | 24]);
    let numbered = |id: u32, to: u32| words(&[0, 0, 0, 1 << 16, id, to]);
    let kind: Vec<u8> = "PIPL".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let resources = [
        named,
        numbered(16000, SUB | 48),
        numbered(1033, 72),
        words(&[data, pipl.len() as u32, 0, 0]),
        [&4u16.to_le_bytes()[..], &kind].concat(),
    ];
    let resources = put(&mut s, &resources.concat());

    let len = s.len() as u32;
    let mut directories = [0u32; 32];
    directories[..2].copy_from_slice(&[exported, 40]);
    if !needs.is_empty() {
        directories[2..4].copy_from_slice(&[imported, imports.len() as u32]);
    }
    if !pipl.is_empty() {
        directories[4..6].copy_from_slice(&[resources, 98]);
    }
    let mut file = vec![0u8; 0x40];
    file[..2].copy_from_slice(b"MZ");
    file[0x3c] = 0x40;
    file.extend(b"PE\0\0");
    // One section, for x64; with 240 bytes of what follows; a library.
    file.extend(words(&[0x0001_8664, 0, 0, 0, 0x2022_00f0]));
    // PE32+; the size of the code; no function to call at the start.
    file.extend(words(&[0x020b, len, 0, 0, 0, AT]));
    // Its address, how it lies in memory and in the file, for Windows 6.0.
    file.extend(0x1_8000_0000_u64.to_le_bytes());
    file.extend(words(&[AT, 0x200, 6, 0, 6, 0]));
    file.extend(words(&[AT + len.next_multiple_of(AT), HEADERS as u32, 0]));
    // With windows; it may lie anywhere and has no code on the stack.
    file.extend(words(&[0x0160_0002]));
    for size in [0x10_0000_u64, 0x1000, 0x10_0000, 0x1000] {
        file.extend(size.to_le_bytes());
    }
    file.extend(words(&[0, 16]));
    file.extend(words(&directories));
    file.extend(b".all\0\0\0\0");
    let on_disk = len.next_multiple_of(0x200);
    file.extend(words(&[len, AT, on_disk, HEADERS as u32, 0, 0, 0]));
    // Code and data, to run, read and write.
    file.extend(words(&[0xe000_0060]));
    file.resize(HEADERS, 0);
    file.extend(&s);
    file.resize(HEADERS + on_disk as usize, 0);
    file
}

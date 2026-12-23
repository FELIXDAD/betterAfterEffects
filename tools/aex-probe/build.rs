//! On Windows the plug-in's PiPLs are resources of its DLL. They are written
//! here as a compiled resource file (`.res`, the format rc.exe writes) for the
//! linker, laid out as Windows plug-ins have them: a reserved word, then
//! little-endian, four-character codes reversed, strings padded to four bytes.
//! macOS bundles get theirs from `run.py`.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/flags.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let flags = std::fs::read_to_string("src/flags.rs").expect("src/flags.rs");
    let pipls = [
        pipl("BAE Probe", "EffectMain", declared(&flags, "SMART")),
        pipl("BAE Probe Legacy", "LegacyMain", declared(&flags, "LEGACY")),
    ];
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("probe.res");
    std::fs::write(&out, resource_file(&pipls)).expect("the resource file");
    println!("cargo:rustc-link-arg-cdylib={}", out.display());
}

/// `out_flags` and `out_flags2` of `name` in `src/flags.rs`.
fn declared(flags: &str, name: &str) -> [u32; 2] {
    let head = format!("const {name}: [u32; 2] = [");
    let rest = &flags[flags.find(&head).expect(name) + head.len()..];
    let list = &rest[..rest.find(']').expect("the end of the list")];
    let mut words = list.split(',').map(|w| {
        let w = w.trim().trim_start_matches("0x").replace('_', "");
        u32::from_str_radix(&w, 16).expect("a hexadecimal word")
    });
    [words.next().unwrap(), words.next().unwrap()]
}

fn padded(mut b: Vec<u8>) -> Vec<u8> {
    b.resize(b.len().div_ceil(4) * 4, 0);
    b
}

fn pascal(s: &str) -> Vec<u8> {
    let mut b = vec![s.len() as u8];
    b.extend(s.as_bytes());
    padded(b)
}

fn reversed(code: &[u8; 4]) -> Vec<u8> {
    code.iter().rev().copied().collect()
}

fn pipl(name: &str, entry: &str, [flags, flags2]: [u32; 2]) -> Vec<u8> {
    let mut entry_c = entry.as_bytes().to_vec();
    entry_c.push(0);
    let props: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"kind", reversed(b"eFKT")),
        (b"name", pascal(name)),
        (b"catg", pascal("BAE")),
        (b"8664", padded(entry_c)),
        (b"ePVR", [2u16.to_le_bytes(), 0u16.to_le_bytes()].concat()),
        (b"eSVR", [13u16.to_le_bytes(), 28u16.to_le_bytes()].concat()),
        (b"eVER", (1u32 << 19).to_le_bytes().to_vec()),
        (b"eINF", vec![0, 0]),
        (b"eGLO", flags.to_le_bytes().to_vec()),
        (b"eGL2", flags2.to_le_bytes().to_vec()),
        (b"eMNA", pascal(name)),
        (b"aeFL", vec![0; 4]),
    ];
    let mut out = vec![1, 0];
    out.extend(0u32.to_le_bytes());
    out.extend((props.len() as u32).to_le_bytes());
    for (key, data) in props {
        out.extend(reversed(b"8BIM"));
        out.extend(reversed(key));
        out.extend(0u32.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(padded(data));
    }
    out
}

/// A `.res` file: the empty entry first, then one `PIPL` resource (the name
/// rc.exe gives the type) for each PiPL, numbered from 16000.
fn resource_file(pipls: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    entry(&mut out, &[0xFFFF, 0], 0, 0, &[]);
    let ty: Vec<u16> = "PIPL".encode_utf16().chain([0]).collect();
    for (i, data) in pipls.iter().enumerate() {
        // Discardable, moveable, pure; English (United States).
        entry(&mut out, &ty, 16000 + i as u16, 0x1030, data);
    }
    out
}

fn entry(out: &mut Vec<u8>, ty: &[u16], id: u16, memory: u16, data: &[u8]) {
    let mut names: Vec<u8> = ty.iter().flat_map(|c| c.to_le_bytes()).collect();
    names.extend(0xFFFFu16.to_le_bytes());
    names.extend(id.to_le_bytes());
    names = padded(names);
    let header = 8 + names.len() + 16;
    out.extend((data.len() as u32).to_le_bytes());
    out.extend((header as u32).to_le_bytes());
    out.extend(names);
    out.extend(0u32.to_le_bytes());
    out.extend(memory.to_le_bytes());
    out.extend((if data.is_empty() { 0u16 } else { 0x0409 }).to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(padded(data.to_vec()));
}

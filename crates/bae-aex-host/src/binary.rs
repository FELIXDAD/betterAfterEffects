//! Reading a plug-in's PiPL resources from its files without running it.
//!
//! * macOS: a `.plugin` bundle keeps them in a classic resource file,
//!   `Contents/Resources/*.rsrc` (resource type `PiPL`), big-endian.
//! * Windows: an `.aex` is a DLL with `PiPL` resources (the type is a name,
//!   not a number); the PiPL inside is little-endian, two reserved bytes
//!   first, and its four-character codes are stored reversed.
//!
//! One binary may hold several PiPLs, one per effect it implements. A PiPL is
//! a list of properties: vendor (`8BIM`), key, id, length, then the data.

use std::path::{Path, PathBuf};

use crate::error::{HostError, Result};
use crate::pipl::{
    CodeArch, DescriptorSource, EffectVersion, EntryPoint, MatchName, PluginDescriptor, PluginKind,
    RawOutFlags, SpecVersion, VersionStage,
};

fn bad(reason: &'static str) -> HostError {
    HostError::Format { reason }
}

/// Byte order of a PiPL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// macOS.
    Big,
    /// Windows.
    Little,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    order: Order,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self
            .bytes
            .get(self.at..self.at + n)
            .ok_or(bad("PiPL ends early"))?;
        self.at += n;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(match self.order {
            Order::Big => u32::from_be_bytes(b),
            Order::Little => u32::from_le_bytes(b),
        })
    }

    /// A four-character code, in reading order.
    fn code(&mut self) -> Result<[u8; 4]> {
        let mut c: [u8; 4] = self.take(4)?.try_into().unwrap();
        if self.order == Order::Little {
            c.reverse();
        }
        Ok(c)
    }
}

/// One PiPL property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    /// Who defined the key (`8BIM` for every key AE reads).
    pub vendor: [u8; 4],
    /// What the property is (`name`, `eMNA`, `eGLO` …).
    pub key: [u8; 4],
    /// Its value, without the padding after it.
    pub data: Vec<u8>,
}

/// The properties of a PiPL resource.
pub fn properties(bytes: &[u8], order: Order) -> Result<Vec<Property>> {
    let mut r = Reader {
        bytes,
        at: if order == Order::Little { 2 } else { 0 },
        order,
    };
    let _version = r.u32()?;
    let count = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let vendor = r.code()?;
        let key = r.code()?;
        let _id = r.u32()?;
        let len = r.u32()? as usize;
        let data = r.take(len)?.to_vec();
        // Each property's data is padded to four bytes, after its length
        // (Adobe's PiPL tools; the after-effects crate pads Windows strings
        // inside the length instead, which comes to the same).
        r.at += (4 - len % 4) % 4;
        out.push(Property { vendor, key, data });
    }
    Ok(out)
}

fn pascal(data: &[u8]) -> Option<String> {
    let n = usize::from(*data.first()?);
    Some(String::from_utf8_lossy(data.get(1..1 + n)?).into_owned())
}

fn c_string(data: &[u8]) -> String {
    let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// `vers` / `eVER`: major (7 bits), minor (4), bug (4), stage (2), build (9).
fn version(v: u32) -> EffectVersion {
    EffectVersion {
        major: ((v >> 19) & 0x7f) as u16,
        minor: ((v >> 15) & 0xf) as u16,
        bug: ((v >> 11) & 0xf) as u16,
        stage: match (v >> 9) & 0x3 {
            0 => VersionStage::Develop,
            1 => VersionStage::Alpha,
            2 => VersionStage::Beta,
            _ => VersionStage::Release,
        },
        build: v & 0x1ff,
    }
}

/// What a PiPL says about the plug-in.
pub fn descriptor(props: &[Property], order: Order) -> Result<PluginDescriptor> {
    let word = |data: &[u8]| -> Option<u32> {
        let b: [u8; 4] = data.get(..4)?.try_into().ok()?;
        Some(match order {
            Order::Big => u32::from_be_bytes(b),
            Order::Little => u32::from_le_bytes(b),
        })
    };
    let half = |data: &[u8], i: usize| -> Option<u16> {
        let b: [u8; 2] = data.get(2 * i..2 * i + 2)?.try_into().ok()?;
        Some(match order {
            Order::Big => u16::from_be_bytes(b),
            Order::Little => u16::from_le_bytes(b),
        })
    };
    let get = |key: &[u8; 4]| props.iter().find(|p| &p.key == key).map(|p| &p.data[..]);
    let kind = match get(b"kind") {
        Some(d) => {
            let mut code: [u8; 4] = d.get(..4).ok_or(bad("short kind"))?.try_into().unwrap();
            if order == Order::Little {
                code.reverse();
            }
            match &code {
                b"eFKT" => PluginKind::Effect,
                b"AEgx" | b"AEgp" => PluginKind::Aegp,
                b"FXIF" => PluginKind::Aeio,
                other => PluginKind::Other(String::from_utf8_lossy(other).into_owned()),
            }
        }
        None => return Err(bad("PiPL without a kind")),
    };
    let entry_points = props
        .iter()
        .filter_map(|p| {
            let arch = match &p.key {
                b"mi64" => CodeArch::MacX64,
                b"ma64" => CodeArch::MacArm64,
                b"8664" => CodeArch::WindowsX64,
                _ => return None,
            };
            let symbol = match arch {
                CodeArch::WindowsX64 => c_string(&p.data),
                _ => pascal(&p.data)?,
            };
            Some(EntryPoint { arch, symbol })
        })
        .collect();
    // Only effects need a match name; other kinds go by their name.
    let match_name = get(b"eMNA")
        .or(get(b"name").filter(|_| kind != PluginKind::Effect))
        .and_then(pascal)
        .ok_or(bad("PiPL without a match name"));
    Ok(PluginDescriptor {
        kind,
        name: get(b"name").and_then(pascal).unwrap_or_default(),
        category: get(b"catg").and_then(pascal).unwrap_or_default(),
        match_name: MatchName::new(match_name?)?,
        version: version(get(b"eVER").and_then(word).unwrap_or(0)),
        spec_version: SpecVersion {
            major: get(b"eSVR").and_then(|d| half(d, 0)).unwrap_or(0),
            minor: get(b"eSVR").and_then(|d| half(d, 1)).unwrap_or(0),
        },
        entry_points,
        declared_flags: RawOutFlags {
            flags: get(b"eGLO").and_then(word).unwrap_or(0),
            flags2: get(b"eGL2").and_then(word).unwrap_or(0),
        },
        support_url: get(b"eURL").and_then(pascal),
        search_keywords_json: None,
        description: None,
        source: DescriptorSource::Pipl,
    })
}

/// The resources of type `ty` in a classic macOS resource file: id and data.
pub fn mac_resources<'a>(file: &'a [u8], ty: &[u8; 4]) -> Result<Vec<(i16, &'a [u8])>> {
    let be32 = |at: usize| -> Result<usize> {
        let b: [u8; 4] = file
            .get(at..at + 4)
            .ok_or(bad("resource file ends early"))?
            .try_into()
            .unwrap();
        Ok(u32::from_be_bytes(b) as usize)
    };
    let be16 = |at: usize| -> Result<usize> {
        let b: [u8; 2] = file
            .get(at..at + 2)
            .ok_or(bad("resource file ends early"))?
            .try_into()
            .unwrap();
        Ok(usize::from(u16::from_be_bytes(b)))
    };
    let data = be32(0)?;
    let map = be32(4)?;
    let types = map + be16(map + 24)?;
    let mut out = Vec::new();
    for t in 0..=be16(types)? {
        let entry = types + 2 + 8 * t;
        if file.get(entry..entry + 4) != Some(&ty[..]) {
            continue;
        }
        let refs = types + be16(entry + 6)?;
        for r in 0..=be16(entry + 4)? {
            let at = refs + 12 * r;
            let id = be16(at)? as u16 as i16;
            let offset = data + (be32(at + 4)? & 0x00ff_ffff);
            let len = be32(offset)?;
            let bytes = file
                .get(offset + 4..offset + 4 + len)
                .ok_or(bad("resource data out of the file"))?;
            out.push((id, bytes));
        }
    }
    Ok(out)
}

/// The resources whose type is the name `ty` (any case) in a Windows DLL:
/// id and data.
pub fn pe_resources<'a>(dll: &'a [u8], ty: &str) -> Result<Vec<(u32, &'a [u8])>> {
    let le32 = |at: usize| -> Result<usize> {
        let b: [u8; 4] = dll
            .get(at..at + 4)
            .ok_or(bad("DLL ends early"))?
            .try_into()
            .unwrap();
        Ok(u32::from_le_bytes(b) as usize)
    };
    let le16 = |at: usize| -> Result<usize> {
        let b: [u8; 2] = dll
            .get(at..at + 2)
            .ok_or(bad("DLL ends early"))?
            .try_into()
            .unwrap();
        Ok(usize::from(u16::from_le_bytes(b)))
    };
    if dll.get(..2) != Some(b"MZ") {
        return Err(bad("not a DLL"));
    }
    let pe = le32(0x3c)?;
    if dll.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err(bad("not a PE file"));
    }
    let sections = le16(pe + 6)?;
    let optional = pe + 24;
    let optional_len = le16(pe + 20)?;
    // PE32+ (64-bit) data directories start 112 bytes in, PE32's 96.
    let dirs = optional
        + match le16(optional)? {
            0x20b => 112,
            _ => 96,
        };
    let rsrc_rva = le32(dirs + 2 * 8)?;
    if rsrc_rva == 0 {
        return Ok(Vec::new());
    }
    let table = optional + optional_len;
    let to_file = |rva: usize| -> Result<usize> {
        for s in 0..sections {
            let h = table + 40 * s;
            let (size, addr, raw) = (
                le32(h + 8)?.max(le32(h + 16)?),
                le32(h + 12)?,
                le32(h + 20)?,
            );
            if (addr..addr + size).contains(&rva) {
                return Ok(raw + rva - addr);
            }
        }
        Err(bad("resource outside every section"))
    };
    let root = to_file(rsrc_rva)?;
    let entries = |dir: usize| -> Result<Vec<(usize, usize)>> {
        let n = le16(dir + 12)? + le16(dir + 14)?;
        (0..n)
            .map(|i| Ok((le32(dir + 16 + 8 * i)?, le32(dir + 20 + 8 * i)?)))
            .collect()
    };
    let name = |at: usize| -> Result<String> {
        let n = le16(root + at)?;
        let units = (0..n)
            .map(|i| le16(root + at + 2 + 2 * i).map(|u| u as u16))
            .collect::<Result<Vec<_>>>()?;
        Ok(String::from_utf16_lossy(&units))
    };
    const DIR: usize = 0x8000_0000;
    let mut out = Vec::new();
    for (type_name, sub) in entries(root)? {
        // Resource type names are matched ignoring case: rc.exe stores
        // "PiPL" as "PIPL".
        if type_name & DIR == 0
            || sub & DIR == 0
            || !name(type_name & !DIR)?.eq_ignore_ascii_case(ty)
        {
            continue;
        }
        for (id, langs) in entries(root + (sub & !DIR))? {
            if langs & DIR == 0 {
                continue;
            }
            for (_, leaf) in entries(root + (langs & !DIR))? {
                let at = to_file(le32(root + leaf)?)?;
                let len = le32(root + leaf + 4)?;
                let bytes = dll
                    .get(at..at + len)
                    .ok_or(bad("resource data out of the file"))?;
                out.push(((id & !DIR) as u32, bytes));
            }
        }
    }
    Ok(out)
}

/// A plug-in file: its code, and the effects its PiPLs describe (in order;
/// an effect's index is what the runner loads).
#[derive(Clone, Debug)]
pub struct PluginFile {
    /// The executable to load.
    pub library: PathBuf,
    /// One per PiPL.
    pub effects: Vec<PluginDescriptor>,
}

/// `CFBundleExecutable` of an XML Info.plist.
fn bundle_executable(plist: &str) -> Option<&str> {
    let after = &plist[plist.find("<key>CFBundleExecutable</key>")? + 29..];
    let start = after.find("<string>")? + 8;
    let len = after[start..].find("</string>")?;
    Some(after[start..start + len].trim())
}

/// Reads a `.plugin` / `.bundle` or an `.aex` without running it.
pub fn read_plugin(path: &Path) -> std::result::Result<PluginFile, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut effects = Vec::new();
    let library = if path.is_dir() {
        // macOS bundle: the executable its Info.plist names (else one named
        // like the bundle); its PiPLs are in the resource files.
        let plist = std::fs::read_to_string(path.join("Contents/Info.plist")).unwrap_or_default();
        let name = match bundle_executable(&plist) {
            Some(n) => n.into(),
            None => path
                .file_stem()
                .ok_or_else(|| fail(&"no bundle name"))?
                .to_owned(),
        };
        // A bundle without resource files has no PiPL.
        let resources = std::fs::read_dir(path.join("Contents/Resources"))
            .into_iter()
            .flatten();
        for entry in resources {
            let file = entry.map_err(|e| fail(&e))?.path();
            if file.extension().is_some_and(|e| e == "rsrc") {
                let bytes = std::fs::read(&file).map_err(|e| fail(&e))?;
                for (_, pipl) in mac_resources(&bytes, b"PiPL").map_err(|e| fail(&e))? {
                    let props = properties(pipl, Order::Big).map_err(|e| fail(&e))?;
                    effects.push(descriptor(&props, Order::Big).map_err(|e| fail(&e))?);
                }
            }
        }
        path.join("Contents/MacOS").join(name)
    } else {
        let bytes = std::fs::read(path).map_err(|e| fail(&e))?;
        for (_, pipl) in pe_resources(&bytes, "PiPL").map_err(|e| fail(&e))? {
            let props = properties(pipl, Order::Little).map_err(|e| fail(&e))?;
            effects.push(descriptor(&props, Order::Little).map_err(|e| fail(&e))?);
        }
        path.to_owned()
    };
    Ok(PluginFile { library, effects })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pipl::{CodeArch, EntryPoint, PluginKind};

    /// Windows PiPLs from Adobe's tools give each property's length without
    /// its padding; the after-effects crate pads strings inside the length.
    /// Both read the same.
    #[test]
    fn windows_properties_read_the_same_padded_either_way() {
        let pipl = |inside: bool| {
            let mut b = vec![1, 0];
            b.extend(0u32.to_le_bytes());
            b.extend(2u32.to_le_bytes());
            for (key, value) in [(b"name", "Glow"), (b"catg", "Vendor")] {
                let mut data = vec![value.len() as u8];
                data.extend(value.as_bytes());
                let pad = (4 - data.len() % 4) % 4;
                let len = if inside { data.len() + pad } else { data.len() };
                b.extend(b"MIB8");
                b.extend(key.iter().rev());
                b.extend(0u32.to_le_bytes());
                b.extend((len as u32).to_le_bytes());
                b.extend(&data);
                b.extend(std::iter::repeat_n(0, pad));
            }
            b
        };
        let read = |b: &[u8]| -> Vec<(String, Option<String>)> {
            properties(b, Order::Little)
                .unwrap()
                .iter()
                .map(|p| {
                    (
                        String::from_utf8_lossy(&p.key).into_owned(),
                        pascal(&p.data),
                    )
                })
                .collect()
        };
        let want = vec![
            ("name".to_owned(), Some("Glow".to_owned())),
            ("catg".to_owned(), Some("Vendor".to_owned())),
        ];
        assert_eq!(read(&pipl(false)), want);
        assert_eq!(read(&pipl(true)), want);
    }

    /// A Windows plug-in built as rc.exe and the linker build them
    /// (`tests/data/make_glow_aex.sh`).
    #[test]
    fn windows_plugins_are_read_from_their_dll_resources() {
        let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/glow.aex"));
        let file = read_plugin(path).unwrap();
        assert_eq!(file.effects.len(), 1);
        let d = &file.effects[0];
        assert_eq!(
            (
                &d.kind,
                d.name.as_str(),
                d.category.as_str(),
                d.match_name.as_str()
            ),
            (&PluginKind::Effect, "Glow", "Vendor", "Vendor Glow")
        );
        assert_eq!(
            d.entry_points,
            [EntryPoint {
                arch: CodeArch::WindowsX64,
                symbol: "EffectMain".into()
            }]
        );
        assert_eq!(
            (d.version.major, d.spec_version.major, d.spec_version.minor),
            (2, 13, 28)
        );
        assert_eq!(
            (d.declared_flags.flags, d.declared_flags.flags2),
            (0x0200_0000, 0x1400)
        );
    }

    /// A PiPL as macOS stores it.
    pub(crate) fn pipl_props(props: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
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

    fn pascal_bytes(s: &str) -> Vec<u8> {
        let mut v = vec![s.len() as u8];
        v.extend(s.as_bytes());
        v
    }

    /// A `.plugin` bundle at `dir` with one PiPL and an empty executable.
    #[cfg(target_os = "macos")]
    pub(crate) fn bundle(dir: &Path, pipl: &[u8]) {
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
    fn rsrc(pipl: &[u8]) -> Vec<u8> {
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

    #[test]
    fn a_mac_bundle_pipl_describes_the_effect() {
        let mut version = 1u32 << 19; // 1.0.0 develop
        version |= 7;
        let pipl = pipl_props(&[
            (b"kind", b"eFKT".to_vec()),
            (b"name", pascal_bytes("Simplest")),
            (b"catg", pascal_bytes("Sample Plug-ins")),
            (b"mi64", pascal_bytes("EffectMain")),
            (b"ma64", pascal_bytes("EffectMain")),
            (b"eSVR", [0, 13, 0, 28].to_vec()),
            (b"eVER", version.to_be_bytes().to_vec()),
            (b"eGLO", 0x0200_0040u32.to_be_bytes().to_vec()),
            (b"eGL2", 0x0800_0000u32.to_be_bytes().to_vec()),
            (b"eMNA", pascal_bytes("ADBE Simplest")),
        ]);
        let file = rsrc(&pipl);
        let found = mac_resources(&file, b"PiPL").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 16000);
        let d = descriptor(&properties(found[0].1, Order::Big).unwrap(), Order::Big).unwrap();
        assert_eq!(d.kind, PluginKind::Effect);
        assert_eq!(d.name, "Simplest");
        assert_eq!(d.category, "Sample Plug-ins");
        assert_eq!(d.match_name.as_str(), "ADBE Simplest");
        assert_eq!((d.spec_version.major, d.spec_version.minor), (13, 28));
        assert_eq!((d.version.major, d.version.build), (1, 7));
        assert_eq!(d.declared_flags.flags, 0x0200_0040);
        assert_eq!(d.declared_flags.flags2, 0x0800_0000);
        assert_eq!(
            d.entry_points,
            [
                EntryPoint {
                    arch: CodeArch::MacX64,
                    symbol: "EffectMain".into()
                },
                EntryPoint {
                    arch: CodeArch::MacArm64,
                    symbol: "EffectMain".into()
                },
            ]
        );
    }

    #[test]
    fn a_windows_pipl_reads_reversed_codes_and_little_endian_words() {
        let mut b = vec![1, 0];
        b.extend(0u32.to_le_bytes());
        b.extend(3u32.to_le_bytes());
        let mut prop = |key: &[u8; 4], data: &[u8]| {
            b.extend(b"MIB8");
            let mut k = *key;
            k.reverse();
            b.extend(k);
            b.extend(0u32.to_le_bytes());
            b.extend((data.len() as u32).to_le_bytes());
            b.extend(data);
        };
        let mut kind = *b"eFKT";
        kind.reverse();
        prop(b"kind", &kind);
        prop(b"8664", b"EffectMain\0\0");
        let mut name = vec![4u8];
        name.extend(b"Glow\0\0\0");
        prop(b"eMNA", &name);
        let d = descriptor(&properties(&b, Order::Little).unwrap(), Order::Little).unwrap();
        assert_eq!(d.kind, PluginKind::Effect);
        assert_eq!(d.match_name.as_str(), "Glow");
        assert_eq!(d.entry_points[0].symbol, "EffectMain");
    }
}

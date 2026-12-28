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

/// Who defined every property AE reads.
const VENDOR: [u8; 4] = *b"8BIM";

/// The properties of a PiPL whose lengths or whose count are wrong, so that [`properties`]
/// loses its way: each begins with [`VENDOR`], and all up to the next one is its data (what
/// is in it says how much of that counts: [`cut_text`]).
fn realigned(bytes: &[u8], order: Order) -> Vec<Property> {
    let code = |at: usize| {
        let code = bytes.get(at..at + 4)?;
        let mut code: [u8; 4] = code.try_into().expect("four bytes");
        if order == Order::Little {
            code.reverse();
        }
        Some(code)
    };
    // (Vendor, key, id and length.)
    const HEAD: usize = 16;
    let begins = |at: &usize| {
        let key = code(at + 4).filter(|key| key.iter().all(|b| (b' '..=b'~').contains(b)));
        code(*at) == Some(VENDOR) && key.is_some() && at + HEAD <= bytes.len()
    };
    let starts: Vec<usize> = (0..bytes.len()).filter(begins).collect();
    let ends = starts.iter().skip(1).copied().chain([bytes.len()]);
    let property = |(at, end): (&usize, usize)| {
        Some(Property {
            vendor: VENDOR,
            key: code(at + 4)?,
            data: bytes.get(at + HEAD..end)?.to_vec(),
        })
    };
    starts.iter().zip(ends).filter_map(property).collect()
}

/// A text of a PiPL: UTF-8, or else (on Windows) in the system's ANSI code page, as AE
/// reads it. Plug-ins translated for Chinese Windows have their names in GBK.
fn letters(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        #[cfg(windows)]
        Err(_) => {
            use bae_platform::code_page;
            code_page::decode(code_page::ansi(), bytes)
                .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned())
        }
        #[cfg(not(windows))]
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn pascal(data: &[u8]) -> Option<String> {
    let n = usize::from(*data.first()?);
    Some(letters(data.get(1..1 + n)?))
}

/// [`pascal`] where the length can be more than there is: up to the end, or to a zero.
fn cut_text(data: &[u8]) -> Option<String> {
    let (n, bytes) = data.split_first()?;
    let bytes = &bytes[..bytes.len().min(usize::from(*n))];
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    Some(letters(&bytes[..end]))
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
    described(props, order, pascal)
}

/// What the PiPL `bytes` says, also where it is not as Adobe's tools make it: AE reads those
/// of 63 of Continuum's effects, which say of a text or a property that it is longer or
/// shorter than it is. One that can be read as it should be is read as nothing else.
pub fn read_pipl(bytes: &[u8], order: Order) -> Result<PluginDescriptor> {
    let read = properties(bytes, order).and_then(|props| descriptor(&props, order));
    if let Ok(d) = &read
        && !d.name.is_empty()
        && !d.entry_points.is_empty()
    {
        return read;
    }
    // (A text that makes no sense is none.)
    let sensible = |text: &str, most: usize| {
        !text.is_empty() && text.chars().count() <= most && !text.chars().any(char::is_control)
    };
    let again = described(&realigned(bytes, order), order, cut_text)
        .ok()
        .filter(|d| sensible(d.match_name.as_str(), MatchName::MAX_BYTES) && sensible(&d.name, 63));
    match (read, again) {
        (Err(_), Some(again)) => Ok(again),
        (Ok(mut d), Some(again)) if d.match_name == again.match_name => {
            if d.name.is_empty() {
                d.name = again.name;
            }
            if d.entry_points.is_empty() {
                d.entry_points = again.entry_points;
            }
            Ok(d)
        }
        (read, _) => read,
    }
}

/// [`descriptor`], its texts read by `text`.
fn described(
    props: &[Property],
    order: Order,
    text: fn(&[u8]) -> Option<String>,
) -> Result<PluginDescriptor> {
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
                _ => text(&p.data)?,
            };
            Some(EntryPoint { arch, symbol })
        })
        .collect();
    // Only effects need a match name; other kinds go by their name.
    let match_name = get(b"eMNA")
        .or(get(b"name").filter(|_| kind != PluginKind::Effect))
        .and_then(text)
        .ok_or(bad("PiPL without a match name"));
    Ok(PluginDescriptor {
        kind,
        name: get(b"name").and_then(text).unwrap_or_default(),
        category: get(b"catg").and_then(text).unwrap_or_default(),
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
        support_url: get(b"eURL").and_then(text),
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

/// A Windows program or library (a PE file), to read what is in it.
struct Dll<'a> {
    bytes: &'a [u8],
    /// Where its data directories are.
    directories: usize,
    /// Its section headers: where, and how many.
    sections: (usize, usize),
}

impl<'a> Dll<'a> {
    fn of(bytes: &'a [u8]) -> Result<Self> {
        let mut dll = Dll {
            bytes,
            directories: 0,
            sections: (0, 0),
        };
        if bytes.get(..2) != Some(b"MZ") {
            return Err(bad("not a DLL"));
        }
        let pe = dll.u32(0x3c)?;
        if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
            return Err(bad("not a PE file"));
        }
        let optional = pe + 24;
        // PE32+ (64-bit) data directories start 112 bytes in, PE32's 96.
        let in_optional = match dll.u16(optional)? {
            0x20b => 112,
            _ => 96,
        };
        dll.directories = optional + in_optional;
        dll.sections = (optional + dll.u16(pe + 20)?, dll.u16(pe + 6)?);
        Ok(dll)
    }

    fn u32(&self, at: usize) -> Result<usize> {
        let b = self.bytes.get(at..at + 4).ok_or(bad("DLL ends early"))?;
        Ok(u32::from_le_bytes(b.try_into().unwrap()) as usize)
    }

    fn u16(&self, at: usize) -> Result<usize> {
        let b = self.bytes.get(at..at + 2).ok_or(bad("DLL ends early"))?;
        Ok(usize::from(u16::from_le_bytes(b.try_into().unwrap())))
    }

    /// Where data directory `n` is once it is loaded; none.
    fn directory(&self, n: usize) -> Result<Option<usize>> {
        Ok(Some(self.u32(self.directories + 8 * n)?).filter(|rva| *rva != 0))
    }

    /// Where in the file that is which is at `rva` once it is loaded.
    fn in_file(&self, rva: usize) -> Result<usize> {
        let (table, sections) = self.sections;
        for s in 0..sections {
            let h = table + 40 * s;
            let (size, addr, raw) = (
                self.u32(h + 8)?.max(self.u32(h + 16)?),
                self.u32(h + 12)?,
                self.u32(h + 20)?,
            );
            if (addr..addr + size).contains(&rva) {
                return Ok(raw + rva - addr);
            }
        }
        Err(bad("data outside every section"))
    }
}

/// The names of the DLLs that the Windows DLL `bytes` needs to be loaded (not of those it
/// loads itself later).
pub fn pe_imports(bytes: &[u8]) -> Result<Vec<String>> {
    let dll = Dll::of(bytes)?;
    let Some(table) = dll.directory(1)? else {
        return Ok(Vec::new());
    };
    let table = dll.in_file(table)?;
    let mut names = Vec::new();
    // (Twenty bytes for each; one of zeros ends them.)
    for at in (table..).step_by(20) {
        let name = dll.u32(at + 12)?;
        if name == 0 {
            break;
        }
        let name = bytes.get(dll.in_file(name)?..);
        names.push(c_string(name.ok_or(bad("DLL ends early"))?));
    }
    Ok(names)
}

/// The resources whose type is the name `ty` (any case) in a Windows DLL:
/// id and data.
pub fn pe_resources<'a>(bytes: &'a [u8], ty: &str) -> Result<Vec<(u32, &'a [u8])>> {
    let dll = Dll::of(bytes)?;
    let Some(root) = dll.directory(2)? else {
        return Ok(Vec::new());
    };
    let root = dll.in_file(root)?;
    let entries = |dir: usize| -> Result<Vec<(usize, usize)>> {
        let n = dll.u16(dir + 12)? + dll.u16(dir + 14)?;
        (0..n)
            .map(|i| Ok((dll.u32(dir + 16 + 8 * i)?, dll.u32(dir + 20 + 8 * i)?)))
            .collect()
    };
    let name = |at: usize| -> Result<String> {
        let n = dll.u16(root + at)?;
        let units = (0..n)
            .map(|i| dll.u16(root + at + 2 + 2 * i).map(|u| u as u16))
            .collect::<Result<Vec<_>>>()?;
        Ok(String::from_utf16_lossy(&units))
    };
    const DIR: usize = 0x8000_0000;
    let mut out = Vec::new();
    for (type_name, sub) in entries(root)? {
        // Resource type names are matched ignoring case: rc.exe stores
        // "PiPL" as "PIPL".
        let it_is = match type_name & DIR {
            0 => ty.strip_prefix('#').and_then(|n| n.parse().ok()) == Some(type_name),
            _ => name(type_name & !DIR)?.eq_ignore_ascii_case(ty),
        };
        if sub & DIR == 0 || !it_is {
            continue;
        }
        for (id, langs) in entries(root + (sub & !DIR))? {
            if langs & DIR == 0 {
                continue;
            }
            for (_, leaf) in entries(root + (langs & !DIR))? {
                let at = dll.in_file(dll.u32(root + leaf)?)?;
                let len = dll.u32(root + leaf + 4)?;
                let data = bytes
                    .get(at..at + len)
                    .ok_or(bad("resource data out of the file"))?;
                out.push(((id & !DIR) as u32, data));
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
    /// The file says that Adobe made it ([`made_by_adobe`]).
    pub by_adobe: bool,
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
    let library = library(path).ok_or_else(|| fail(&"no bundle name"))?;
    let by_adobe;
    if path.is_dir() {
        by_adobe = made_by_adobe(path);
        // A bundle without resource files has no PiPL.
        let resources = std::fs::read_dir(path.join("Contents/Resources"))
            .into_iter()
            .flatten();
        for entry in resources {
            let file = entry.map_err(|e| fail(&e))?.path();
            if file.extension().is_some_and(|e| e == "rsrc") {
                let bytes = std::fs::read(&file).map_err(|e| fail(&e))?;
                for (_, pipl) in mac_resources(&bytes, b"PiPL").map_err(|e| fail(&e))? {
                    effects.push(read_pipl(pipl, Order::Big).map_err(|e| fail(&e))?);
                }
            }
        }
    } else {
        let bytes = std::fs::read(path).map_err(|e| fail(&e))?;
        for (_, pipl) in pe_resources(&bytes, "PiPL").map_err(|e| fail(&e))? {
            effects.push(read_pipl(pipl, Order::Little).map_err(|e| fail(&e))?);
        }
        by_adobe = dll_by_adobe(&bytes);
    }
    Ok(PluginFile {
        library,
        effects,
        by_adobe,
    })
}

/// Whether plug-in `path` is one of Adobe's, as its file says. A name that begins with `ADBE`
/// does not: others' plug-ins have such names from the SDK's samples they began as.
pub fn made_by_adobe(path: &Path) -> bool {
    match path.is_dir() {
        true => {
            let plist = std::fs::read(path.join("Contents/Info.plist")).unwrap_or_default();
            plist.windows(10).any(|w| w == b"com.adobe.")
        }
        false => std::fs::read(path).is_ok_and(|dll| dll_by_adobe(&dll)),
    }
}

/// Whether the version resource of a Windows DLL names Adobe as the company.
fn dll_by_adobe(dll: &[u8]) -> bool {
    /// The type of version resources (RT_VERSION).
    const VERSION: &str = "#16";
    // It has names and values in UTF-16, one after another.
    let wide = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let (name, adobe) = (wide("CompanyName"), wide("Adobe"));
    let says = |version: &[u8]| {
        let at = version.windows(name.len()).position(|w| w == name)?;
        // (After the end of the name and what fills it up to four bytes.)
        let value = &version[at + name.len()..];
        let value = &value[value.iter().position(|b| *b != 0)?..];
        value.starts_with(&adobe).then_some(())
    };
    let versions = pe_resources(dll, VERSION).unwrap_or_default();
    versions.iter().any(|(_, version)| says(version).is_some())
}

/// The code of plug-in `path`: the executable a macOS bundle's Info.plist names
/// (else one named like the bundle), or the `.aex` itself. Its PiPLs are in the
/// bundle's resource files, or in the `.aex`.
pub(crate) fn library(path: &Path) -> Option<PathBuf> {
    if !path.is_dir() {
        return Some(path.to_owned());
    }
    let plist = std::fs::read_to_string(path.join("Contents/Info.plist")).unwrap_or_default();
    let name = match bundle_executable(&plist) {
        Some(n) => n.into(),
        None => path.file_stem()?.to_owned(),
    };
    Some(path.join("Contents/MacOS").join(name))
}

/// The functions a plug-in file can have to say itself which effects it has (AE
/// calls one, and goes by what it says: also of a file whose PiPL is broken).
///
/// The third, of the SDK for AE 27, says words to search for and what the effect does
/// after what the second says.
pub const REGISTRATIONS: [&str; 3] = [
    "PluginDataEntryFunction3",
    "PluginDataEntryFunction2",
    "PluginDataEntryFunction",
];

/// The library of plug-in `path` if it has one of [`REGISTRATIONS`]. Only the
/// plug-in process may call it.
pub fn registers_itself(path: &Path) -> Option<PathBuf> {
    let library = library(path)?;
    let bytes = std::fs::read(&library).ok()?;
    // (Names of exports are kept as they are; the others begin with the first one's.)
    let name = REGISTRATIONS[2].as_bytes();
    let has = bytes.windows(name.len()).any(|w| w == name);
    has.then_some(library)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pipl::{CodeArch, EntryPoint, PluginKind};
    use crate::testing::{pascal_bytes, pipl_props, rsrc};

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

    /// A PiPL as Windows stores it, its properties' data with what each says its length is.
    fn windows(count: u32, props: &[(&[u8; 4], &[u8], usize)]) -> Vec<u8> {
        let mut b = vec![1, 0];
        b.extend(0u32.to_le_bytes());
        b.extend(count.to_le_bytes());
        for (key, data, len) in props {
            b.extend(b"MIB8");
            b.extend(key.iter().rev());
            b.extend(0u32.to_le_bytes());
            b.extend((*len as u32).to_le_bytes());
            b.extend(*data);
        }
        b
    }

    /// `s` as a Pascal string, padded to four bytes.
    fn padded(s: &str) -> Vec<u8> {
        let mut data = pascal_bytes(s);
        data.resize(data.len().next_multiple_of(4), 0);
        data
    }

    /// The names of a translated plug-in, in the letters of the system it was made for ("é"
    /// is one byte or two in Windows' code pages, and no UTF-8 in either).
    #[test]
    #[cfg(windows)]
    fn names_are_in_the_systems_letters() {
        use bae_platform::code_page;
        let own = |text: &str| {
            let text = code_page::encode(code_page::ansi(), text).unwrap();
            let mut data = vec![text.len() as u8];
            data.extend(text);
            data.resize(data.len().next_multiple_of(4), 0);
            data
        };
        let [name, category, match_name] = ["Vidéo", "éclat", "Vendor Glow"].map(own);
        let pipl = windows(
            5,
            &[
                (b"kind", b"TKFe", 4),
                (b"name", &name, name.len()),
                (b"catg", &category, category.len()),
                (b"8664", b"Main\0\0\0\0", 8),
                (b"eMNA", &match_name, match_name.len()),
            ],
        );
        let read = read_pipl(&pipl, Order::Little).unwrap();
        let texts = [read.name.as_str(), &read.category, read.match_name.as_str()];
        assert_eq!(texts, ["Vidéo", "éclat", "Vendor Glow"]);
    }

    /// PiPLs that are wrong in one place, or everywhere, in every way that would do it:
    /// all of them say what the right one says.
    #[test]
    fn a_pipl_with_wrong_lengths_is_read_all_the_same() {
        // (A length of its text that fills four bytes, and others that do not.)
        for name in ["BCC Remover", "BCC Glint", "BCC Halftone", "BCC Chroma Key"] {
            let texts = [name, "BCC Lights", "BCC3Chroma Key"].map(padded);
            let bare = [name, "BCC Lights", "BCC3Chroma Key"].map(pascal_bytes);
            let flags = 0x0200_0040_u32.to_le_bytes();
            let with = |texts: &[Vec<u8>; 3], lens: [usize; 3], count| {
                let [n, c, m] = texts;
                windows(
                    count,
                    &[
                        (b"kind", b"TKFe", 4),
                        (b"name", n, lens[0]),
                        (b"catg", c, lens[1]),
                        (b"8664", b"EffectMain\0\0", 11),
                        (b"eGLO", &flags, 4),
                        (b"eMNA", m, lens[2]),
                    ],
                )
            };
            let len = bare.each_ref().map(Vec::len);
            let right = with(&texts, len, 6);
            let read = |b: &[u8]| read_pipl(b, Order::Little);
            let want = read(&right).unwrap();
            assert_eq!(
                (want.name.as_str(), want.match_name.as_str()),
                (name, "BCC3Chroma Key")
            );
            // As it was read before there was another way.
            let strictly = properties(&right, Order::Little).unwrap();
            assert_eq!(descriptor(&strictly, Order::Little).unwrap(), want);

            let mut wrong = vec![
                ("not padded", with(&bare, len, 6)),
                ("longer", with(&texts, len.map(|n| n + 1), 6)),
                ("shorter", with(&texts, len.map(|n| n - 1), 6)),
                ("much longer", with(&texts, len.map(|n| n + 40), 6)),
                ("no length", with(&texts, [0; 3], 6)),
                ("more of them", with(&texts, len, 9)),
                ("fewer of them", with(&texts, len, 5)),
                ("none of them", with(&texts, len, 0)),
                ("after others", [&[0; 7], &right[..]].concat()),
                ("before others", [&right[..], &[0xff; 9]].concat()),
            ];
            // The last one is cut off after its text.
            let cut = right.len() - (texts[2].len() - bare[2].len());
            wrong.push((
                "cut",
                with(&texts, [len[0], len[1], len[2] + 8], 6)[..cut].to_vec(),
            ));
            // The texts say they are longer than they are.
            let mut long = texts.clone();
            long.iter_mut().for_each(|t| t[0] = 63);
            wrong.push(("long texts", with(&long, len, 6)));
            for (what, bytes) in &wrong {
                assert_eq!(read(bytes).as_ref(), Ok(&want), "{what}, {name}");
            }
        }
        // What makes no sense is no name.
        let nameless = windows(
            3,
            &[
                (b"kind", b"TKFe", 4),
                (b"name", b"\x05\x01\x02\x03", 4),
                (b"eMNA", b"\x03\x01\x02\x03", 9),
            ],
        );
        assert!(read_pipl(&nameless, Order::Little).is_err());
        assert!(read_pipl(b"", Order::Little).is_err());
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

    /// The test plug-in is laid out as a linker does it, and what it needs is read from it.
    #[test]
    fn a_dll_says_which_others_it_needs() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Vendor/Needs.aex");
        let needs = ["MSVCP140.dll", "beside.dll"];
        crate::testing::effect_aex(&path, "Vendor Needs", "Needs", 3, &needs);
        let read = read_plugin(&path).unwrap();
        let effect = &read.effects[0];
        assert_eq!(effect.match_name.as_str(), "Vendor Needs");
        assert_eq!((effect.name.as_str(), effect.version.major), ("Needs", 3));
        assert_eq!(effect.entry_points[0].symbol, "EffectMain");
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(pe_imports(&bytes).unwrap(), needs);
        let glow = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/glow.aex");
        assert!(
            pe_imports(&std::fs::read(glow).unwrap())
                .unwrap()
                .is_empty()
        );
        assert!(pe_imports(&bytes[..600]).is_err() && pe_imports(b"MZ").is_err());
    }

    /// Not the name says whose an effect is (others' have Adobe's from the samples they began
    /// as), nor another company's word that it is for Adobe's programs.
    #[test]
    fn a_plug_in_says_who_made_it() {
        let pipl = crate::testing::pipl_props_windows(&[
            (b"kind", b"TKFe".to_vec()),
            (b"8664", b"EffectMain\0".to_vec()),
            (b"eMNA", pascal_bytes("ADBE Checkout")),
        ]);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Checkout.aex");
        for (company, adobe) in [
            (Some("Adobe"), true),
            (Some("Adobe Systems Incorporated"), true),
            (Some("Plug-ins for Adobe"), false),
            (Some(""), false),
            (None, false),
        ] {
            let version = company.map(|c| ("#16", crate::testing::version_resource(c)));
            let resources = [("PIPL", pipl.clone())].into_iter().chain(version);
            let dll = crate::testing::dll(&resources.collect::<Vec<_>>());
            std::fs::write(&path, dll).unwrap();
            let file = read_plugin(&path).unwrap();
            assert_eq!(file.effects[0].match_name.as_str(), "ADBE Checkout");
            assert_eq!(file.by_adobe, adobe, "{company:?}");
            assert_eq!(made_by_adobe(&path), adobe, "{company:?}");
        }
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

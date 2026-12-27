//! What an `.aep` says of the colors of a footage item (`CLRS`), for each kind
//! of file as AE 26.2.1 writes it.
//!
//! BAE until 0.2.1 gave every item what AE gives a solid, Preserve RGB
//! (`prgb`) among it: AE converted no colors of these files. An EXR was not
//! taken for linear light, and with a working space every picture and movie
//! looked different.

use super::color::made;
use super::write::Chunks;
use super::{Chunk, parse_chunks};
use bae_color::ocio::base64;
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};

/// What AE takes a picture for that has no profile.
const SRGB: &str = "sRGB IEC61966-2.1";
/// The code of a placeholder, or of a file that is missing.
const NONE: [u8; 4] = [0; 4];
/// More than any profile has.
const LARGEST: u32 = 16 << 20;

/// The colour space of the project's OCIO configuration a source (`CLRS`) has.
pub(super) fn assigned(colors: &Chunk<'_>) -> Option<String> {
    let at = colors.children.iter().position(|c| c.is(b"ocsp"))?;
    let text = colors.children.get(at + 1).filter(|c| c.is(b"Utf8"))?;
    let text = std::str::from_utf8(text.data).ok()?;
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    (json["baseProfileType"] == 3).then(|| bae_color::ocio::named_in(text))?
}

/// The colors of a source with the importer `code`. `linear`: Interpret As
/// Linear Light, `icc`: the profile in the file, `ocio`: the JSON of its space in a project OCIO
/// manages the colors of.
pub(super) fn written(
    code: &[u8; 4],
    linear: u8,
    icc: Option<&[u8]>,
    ocio: Option<String>,
) -> Chunks {
    let solid = code == b"Soli";
    // Not converted: a solid has the project's colors, and AE knows none of a
    // DPX or a missing file.
    let as_project = solid || matches!(code, b"sDPX" | &NONE);
    // AE looks into these again when it opens the project.
    let asks = matches!(
        code,
        b"ZPEG" | b"MOoV" | b"AVI " | b"MKV " | b"MXFF" | b"MPEG"
    );
    // Of these the file's own space is sRGB when it says nothing, of others
    // AE assigns it.
    let srgb = || profile(SRGB);
    let (own, assigned) = match icc {
        _ if as_project || asks => (None, None),
        Some(icc) => (Some(text(icc, &name_of(icc))), None),
        None if matches!(code, b"TIF " | b"8BPS" | b"TEXT") => (srgb(), None),
        None => (None, srgb()),
    };
    let ocio = ocio.filter(|_| !solid);
    let as_project = as_project && ocio.is_none();
    let assigned = ocio.or(assigned);
    let mut out = Chunks::default();
    let id = icc.filter(|_| own.is_some());
    let id = id.and_then(|icc| icc.get(84..100));
    out.leaf(b"epid", id.unwrap_or(&[255; 16]));
    out.leaf(b"apid", &[255; 16]);
    out.leaf(b"linl", &[linear, 0, 0, 0]);
    out.leaf(b"embp", &[1]);
    out.leaf(b"ipws", &[u8::from(as_project)]);
    if solid {
        out.leaf(b"dcui", &[1]);
        out.leaf(b"prgb", &[1]);
    }
    if let Some(own) = &own {
        out.leaf(b"mcsp", &[1]);
        out.text(own);
    }
    out.leaf(b"Mcsp", &[1]);
    out.text(own.as_deref().unwrap_or(""));
    out.leaf(b"ocsp", &[1]);
    out.text(assigned.as_deref().unwrap_or(""));
    out.leaf(b"hdrm", &[1]);
    out.text("{}");
    out
}

fn text(icc: &[u8], name: &str) -> String {
    serde_json::json!({
        "baseColorProfile": {"colorProfileData": base64(icc), "colorProfileName": name},
        "baseProfileType": 2,
    })
    .to_string()
}

/// AE's profile `name` as a source has it, own or assigned (JSON).
pub(super) fn profile(name: &str) -> Option<String> {
    Some(text(&made(name)?, name))
}

/// The id (`apid`) After Effects has for its profile `name`.
pub(super) fn id_of(name: &str) -> Option<[u8; 16]> {
    Some(
        match name {
            SRGB => 0x1d3f_da2e_db4a_89ab_60a2_3c5f_7c7d_81dd_u128,
            "Rec.709 Gamma 2.4" => 0x601e_9973_29e4_901f_2acc_5b49_7ba3_15f3,
            _ => return None,
        }
        .to_be_bytes(),
    )
}

/// The number of a source BAE writes (`pgui`), which AE keeps and gives a
/// random one: of an item's `id`. Until 0.2.1 it was the id alone.
pub(super) fn number(id: u32) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(b"BAE2");
    out[12..].copy_from_slice(&id.to_be_bytes());
    out
}

/// The inside of a source (`Pin `) with the colors AE gives it, when BAE wrote
/// it until 0.2.1, whoever saved it since: AE keeps the mark, and BAE has no
/// such setting to have asked for it. In a source of AE's or of a later BAE
/// it is what someone chose, and stays.
pub(super) fn mended(pin: &[u8]) -> Option<Vec<u8>> {
    let chunks = parse_chunks(pin, 0).ok()?;
    let data = |id: &[u8; 4]| chunks.iter().find(|c| c.is(id)).map(|c| c.data);
    let number = data(b"pgui")?;
    if number.len() != 16 || number[..12] != [0; 12] {
        return None;
    }
    let colors = chunks.iter().find(|c| c.is_list(b"CLRS"))?;
    let on = |id: &[u8; 4]| colors.child(id).is_some_and(|c| c.data == [1]);
    let code: &[u8; 4] = data(b"sspc")?.get(22..26)?.try_into().ok()?;
    if code == b"Soli" || !on(b"prgb") {
        return None;
    }
    let mut new = Chunks::default();
    if on(b"ipws") {
        let linear = colors.child(b"linl")?.data.first()?;
        let file = chunks.iter().find(|c| c.is_list(b"Als2")).and_then(file_of);
        let icc = file.and_then(|f| embedded(&f, code));
        new.list(b"CLRS", written(code, *linear, icc.as_deref(), None));
    } else {
        // AE has saved it since, with what it knows of the file.
        let mut rest = Chunks::default();
        for c in &colors.children {
            if !c.is(b"prgb") && !c.is(b"dcui") {
                rest.leaf(&c.id, c.data);
            }
        }
        new.list(b"CLRS", rest);
    }
    // Everything else as it was.
    let start = colors.data.as_ptr() as usize - pin.as_ptr() as usize - 12;
    let end = start + 12 + colors.data.len();
    Some([&pin[..start], &new.0, &pin[end..]].concat())
}

/// The file a source is (not a sequence, which has its folder there).
pub(super) fn file_of(alias: &Chunk<'_>) -> Option<String> {
    let json: serde_json::Value = bae_model::read_json(alias.child(b"alas")?.data).ok()?;
    let file = json["target_is_folder"] != true;
    json["fullpath"]
        .as_str()
        .filter(|_| file)
        .map(str::to_owned)
}

/// The RGB profile in the picture at `path`, of the kinds AE does not look
/// into again.
pub(super) fn embedded(path: &str, code: &[u8; 4]) -> Option<Vec<u8>> {
    let read = match code {
        b"png!" => png,
        b"TIF " => tiff,
        b"8BPS" => psd,
        _ => return None,
    };
    let mut file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let icc = read(&mut file).ok()?;
    let whole = icc.get(36..40) == Some(b"acsp") && icc.get(16..20) == Some(b"RGB ");
    (whole && icc.len() > 132).then_some(icc)
}

type Bytes = std::io::Result<Vec<u8>>;
type Picture = std::io::BufReader<std::fs::File>;

fn none() -> Error {
    ErrorKind::NotFound.into()
}

fn take<const N: usize>(file: &mut Picture) -> std::io::Result<[u8; N]> {
    let mut out = [0; N];
    file.read_exact(&mut out)?;
    Ok(out)
}

fn bytes(file: &mut Picture, len: u32) -> Bytes {
    if len > LARGEST {
        return Err(none());
    }
    let mut out = vec![0; len as usize];
    file.read_exact(&mut out)?;
    Ok(out)
}

/// `iCCP`: a name, 0, the method and the profile, compressed.
fn png(file: &mut Picture) -> Bytes {
    if take(file)? != *b"\x89PNG\r\n\x1a\n" {
        return Err(none());
    }
    loop {
        let len = u32::from_be_bytes(take(file)?);
        match &take(file)? {
            b"iCCP" => {
                let data = bytes(file, len)?;
                let end = data.iter().position(|b| *b == 0).ok_or_else(none)?;
                let packed = data.get(end + 2..).ok_or_else(none)?;
                let mut icc = Vec::new();
                flate2::read::ZlibDecoder::new(packed)
                    .take(LARGEST.into())
                    .read_to_end(&mut icc)?;
                return Ok(icc);
            }
            b"IDAT" | b"IEND" => return Err(none()),
            _ => file.seek_relative(i64::from(len) + 4)?,
        }
    }
}

/// Tag 34675 of the first picture.
fn tiff(file: &mut Picture) -> Bytes {
    let little = match &take(file)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return Err(none()),
    };
    let long = |b: [u8; 4]| {
        if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    };
    let short = |b: [u8; 2]| {
        if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    };
    let first = long(take(file)?);
    file.seek(SeekFrom::Start(first.into()))?;
    for _ in 0..short(take(file)?) {
        let (tag, _) = (short(take(file)?), take::<2>(file)?);
        let (len, at) = (long(take(file)?), long(take(file)?));
        if tag == 34675 {
            file.seek(SeekFrom::Start(at.into()))?;
            return bytes(file, len);
        }
    }
    Err(none())
}

/// Image resource 1039.
fn psd(file: &mut Picture) -> Bytes {
    if take(file)? != *b"8BPS" {
        return Err(none());
    }
    file.seek_relative(22)?;
    let palette = u32::from_be_bytes(take(file)?);
    file.seek_relative(palette.into())?;
    let mut left = i64::from(u32::from_be_bytes(take(file)?));
    while left > 0 {
        let (kind, id) = (take::<4>(file)?, u16::from_be_bytes(take(file)?));
        let [name] = take(file)?;
        // The name with its length, and the data, to an even length.
        let name = i64::from(name | 1);
        file.seek_relative(name)?;
        let len = u32::from_be_bytes(take(file)?);
        if kind != *b"8BIM" {
            break;
        }
        if id == 1039 {
            return bytes(file, len);
        }
        let data = i64::from(len) + i64::from(len & 1);
        file.seek_relative(data)?;
        left -= 4 + 2 + 1 + name + 4 + data;
    }
    Err(none())
}

/// What a profile calls itself.
fn name_of(icc: &[u8]) -> String {
    let word = |at: usize| Some(u32::from_be_bytes(*icc.get(at..)?.first_chunk()?) as usize);
    let name = || {
        let tags = (0..word(128)?.min(100)).map(|i| 132 + 12 * i);
        let desc = |at: &usize| icc.get(*at..*at + 4) == Some(b"desc");
        let at = word(tags.into_iter().find(desc)? + 4)?;
        let utf16 = icc.get(at..at + 4)? == b"mluc";
        let (from, len) = if utf16 {
            (at + word(at + 24)?, word(at + 20)?)
        } else {
            (at + 12, word(at + 8)?)
        };
        let text = icc.get(from..from.checked_add(len)?)?;
        Some(if utf16 {
            let units = text.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b));
            char::decode_utf16(units).flatten().collect()
        } else {
            String::from_utf8_lossy(text).into_owned()
        })
    };
    let name: String = name().unwrap_or_default();
    let name = name.trim_end_matches('\0').trim();
    if name.is_empty() { "ICC" } else { name }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn the_profile_in_a_picture_is_found() {
        const P3: &str = "image P3";
        let icc = made(P3).unwrap();
        let word = |n: usize| (n as u32).to_be_bytes();
        let png = |chunks: &[(&[u8; 4], &[u8])]| {
            let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
            for (kind, data) in chunks {
                out.extend([&word(data.len())[..], &kind[..], data, &[0; 4]].concat());
            }
            out
        };
        let mut packed =
            flate2::write::ZlibEncoder::new(b"P3\0\0".to_vec(), flate2::Compression::fast());
        packed.write_all(&icc).unwrap();
        let packed = packed.finish().unwrap();
        // Two tags, the profile's at the end of the file.
        let tiff = |little: bool| {
            let long = |n: usize| {
                let b = word(n);
                if little { [b[3], b[2], b[1], b[0]] } else { b }
            };
            let short = |n: usize| {
                if little {
                    [n as u8, (n >> 8) as u8]
                } else {
                    [(n >> 8) as u8, n as u8]
                }
            };
            let head: &[u8] = if little { b"II*\0" } else { b"MM\0*" };
            let mut out = [head, &long(8), &short(2)].concat();
            for (tag, len, at) in [(256, 1, 4), (34675, icc.len(), 34)] {
                out.extend([&short(tag)[..], &short(7), &long(len), &long(at)].concat());
            }
            [out, icc.clone()].concat()
        };
        let resource = |id: u8, name: &[u8], data: &[u8]| {
            let mut out = [b"8BIM", &[4, id][..], name, &word(data.len()), data].concat();
            out.resize(out.len().next_multiple_of(2), 0);
            out
        };
        let resources = [resource(0, b"\x03abc", b"odd"), resource(15, b"\0\0", &icc)].concat();
        let psd = [
            &b"8BPS"[..],
            &[0; 22],
            &word(3),
            &[0; 3],
            &word(resources.len()),
            &resources,
        ]
        .concat();
        let dir = tempfile::tempdir().unwrap();
        let of = |code: &[u8; 4], file: &[u8]| {
            let path = dir.path().join("picture");
            std::fs::write(&path, file).unwrap();
            embedded(path.to_str().unwrap(), code)
        };
        let with = png(&[(b"IHDR", &[0; 13]), (b"iCCP", &packed), (b"IDAT", &[])]);
        assert!(of(b"png!", &with).as_ref() == Some(&icc));
        assert!(of(b"TIF ", &tiff(true)).as_ref() == Some(&icc));
        assert!(of(b"TIF ", &tiff(false)).as_ref() == Some(&icc));
        assert!(of(b"8BPS", &psd).as_ref() == Some(&icc));
        // None, cut short, and a file AE asks itself.
        assert_eq!(of(b"png!", &png(&[(b"IDAT", &[])])), None);
        assert_eq!(of(b"TIF ", &tiff(true)[..200]), None);
        assert_eq!(of(b"8BPS", &psd[..60]), None);
        assert_eq!(of(b"ZPEG", &with), None);
        assert_eq!(embedded("/nonexistent.png", b"png!"), None);
        assert_eq!(name_of(&icc), P3);
        assert_eq!(name_of(&icc[..140]), "ICC");

        // A file with a profile has it as its own, one without is sRGB.
        let has = |c: Chunks, what: &str| c.0.windows(what.len()).any(|w| w == what.as_bytes());
        assert!(has(written(b"TIF ", 2, Some(&icc), None), P3));
        assert!(!has(written(b"TIF ", 2, Some(&icc), None), SRGB));
        assert!(has(written(b"oEXR", 2, None, None), SRGB));
        assert!(!has(written(b"ZPEG", 2, None, None), "colorProfile"));
        assert!(!has(written(b"sDPX", 2, None, None), "colorProfile"));
        for code in [b"oEXR", b"ZPEG", b"sDPX", &NONE] {
            assert!(!has(written(code, 2, None, None), "prgb"));
        }
        assert!(has(written(b"Soli", 2, None, None), "prgb"));
    }
}

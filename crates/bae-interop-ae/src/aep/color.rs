//! A project's working space in its `.aep`: the JSON after `PwCs` has the ICC
//! profile, which AE goes by (the name alone is an error to it), and `cpid`
//! the profile's id. AE's own profile is kept with the project, for the
//! space AE had; for one chosen in BAE a profile is made from
//! what BAE knows of the space.

use super::{Chunk, PrimTree, Value, pard};
use bae_color::ocio::{self, Config, Management, base64};
use bae_color::primaries::white;
use bae_color::{Adaptation, TransferFunction};
use std::sync::Arc;

/// Where `/project` keeps AE's JSON of its working space, deflated.
const KEPT: &str = "ae:color_profile";

/// No profile, as AE writes it.
const NONE: ([u8; 16], &[u8]) = ([255; 16], b"{}");

/// Whether `attr` of `/project` keeps a profile.
pub(crate) fn is_kept(attr: &str) -> bool {
    attr == KEPT
}

/// The JSON of a project's working space.
fn stated<'a>(root: &'a [Chunk<'_>]) -> Option<&'a [u8]> {
    let mut at = root.iter().skip_while(|c| !c.is(b"PwCs"));
    Some(at.nth(1).filter(|c| c.is(b"Utf8"))?.data)
}

fn json(text: &[u8]) -> serde_json::Value {
    bae_model::read_json(text).unwrap_or_default()
}

fn space_of(json: &serde_json::Value) -> Option<&str> {
    json["baseColorProfile"]["colorProfileName"].as_str()
}

/// The name of a project's working space; `None`: it has none.
pub(super) fn working_space(root: &[Chunk<'_>]) -> Option<String> {
    space_of(&json(stated(root)?)).map(str::to_owned)
}

/// AE's profile of the working space, or what it says of one of OCIO: the
/// attribute that keeps it.
pub(super) fn profile(root: &[Chunk<'_>]) -> Option<(String, Value)> {
    let json = stated(root).filter(|json| *json != NONE.1)?;
    Some((KEPT.to_owned(), Value::Bytes(pard::deflate(json)?.into())))
}

/// The configuration of a project OCIO manages the colors of; `Some(None)`: it cannot be read.
pub(super) fn configuration(project: Option<&PrimTree>) -> Option<Option<Arc<Config>>> {
    let json = super::write::string(project?, super::settings::MANAGEMENT)?;
    let colors = Management::of(json);
    let is = colors.is_ocio();
    is.then(|| ocio::config(colors.configuration()).ok())
}

/// Leaves the colour space of footage `t` to `config` where it is the one a file has that none
/// was chosen for.
pub(super) fn automatic(t: &mut PrimTree, config: Option<&Config>) {
    t.children.iter_mut().for_each(|c| automatic(c, config));
    let Some(space) = super::write::string(t, "color_space") else {
        return;
    };
    let file = super::write::string(t, "file:original").unwrap_or_default();
    if config.is_some_and(|c| c.label_of_file(file).as_deref() == Some(space)) {
        t.spec.attrs.remove("color_space");
    }
}

/// `cpid` and the JSON after `PwCs` for the project's working space; `None`
/// when BAE has no profile of it.
pub(super) fn written(project: Option<&PrimTree>) -> Option<([u8; 16], Vec<u8>)> {
    let name = project
        .and_then(|p| super::write::string(p, "working_space"))
        .filter(|n| !n.is_empty());
    // AE's own, for the space it is of.
    let kept = match project.and_then(|p| super::write::value(p, KEPT)) {
        Some(Value::Bytes(kept)) => pard::inflate(kept),
        _ => None,
    };
    if let Some(text) = kept
        && let value = json(&text)
        && space_of(&value) == name
    {
        let data = value["baseColorProfile"]["colorProfileData"].as_str();
        return Some((data.and_then(profile_id).unwrap_or(NONE.0), text));
    }
    let Some(name) = name else {
        return Some((NONE.0, NONE.1.to_vec()));
    };
    if let Some(config) = configuration(project) {
        return Some((NONE.0, config?.space_json(name)?.into_bytes()));
    }
    let json = serde_json::json!({
        "baseColorProfile": {"colorProfileData": base64(&made(name)?), "colorProfileName": name},
        "baseProfileType": 2,
    });
    Some((NONE.0, json.to_string().into_bytes()))
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The id in a profile's header (bytes 84–99), of the profile in base64.
fn profile_id(data: &str) -> Option<[u8; 16]> {
    let mut out = Vec::new();
    for c in data.as_bytes().get(112..136)?.chunks(4) {
        let mut n = 0u32;
        for b in c {
            n = n << 6 | DIGITS.iter().position(|d| d == b)? as u32;
        }
        out.extend_from_slice(&n.to_be_bytes()[1..]);
    }
    out[..16].try_into().ok()
}

/// An ICC profile (version 4, a matrix and a curve) of the space BAE takes
/// AE's `name` for. After Effects 26.2.1 goes by the name for PQ, HLG and ACEScct and
/// has their formulas itself (measured with profiles of other curves under these names);
/// for others that read the file, `cicp` says PQ and HLG, and the curve's 1 is the
/// highest code.
pub fn made(name: &str) -> Option<Vec<u8>> {
    let space = bae_color::context::ae_working_space(name)?;
    let gamut = space.gamut()?;
    let fixed = |v: f64| ((v * 65536.0).round() as i32).to_be_bytes();
    let numbers = |kind: &[u8; 4], v: &[f64]| -> Vec<u8> {
        let head = [*kind, [0; 4]].concat();
        head.into_iter()
            .chain(v.iter().flat_map(|v| fixed(*v)))
            .collect()
    };
    let curve = |kind: u8, v: &[f64]| -> Vec<u8> {
        let head = [*b"para", [0; 4], [0, kind, 0, 0]].concat();
        head.into_iter()
            .chain(v.iter().flat_map(|v| fixed(*v)))
            .collect()
    };
    let curve = match space.transfer()? {
        TransferFunction::Linear => curve(0, &[1.0]),
        TransferFunction::Gamma(g) => curve(0, &[g]),
        TransferFunction::Srgb => {
            curve(3, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045])
        }
        // BT.2020's exact constants, as BAE decodes it.
        TransferFunction::Rec709 => {
            const A: f64 = 1.099_296_826_809_44;
            const B: f64 = 0.018_053_968_510_807;
            curve(3, &[1.0 / 0.45, 1.0 / A, (A - 1.0) / A, 1.0 / 4.5, 4.5 * B])
        }
        t @ (TransferFunction::Pq | TransferFunction::Hlg | TransferFunction::AcesCct) => {
            const POINTS: u32 = 1024;
            let mut out = [*b"curv", [0; 4], POINTS.to_be_bytes()].concat();
            for i in 0..POINTS {
                let light = t.decode(f64::from(i) / f64::from(POINTS - 1)) / t.decode(1.0);
                out.extend(((light.clamp(0.0, 1.0) * 65535.0).round() as u16).to_be_bytes());
            }
            out
        }
        _ => return None,
    };
    // H.273: Rec. 2020 primaries, the curve, RGB, full range.
    let coded = match space.transfer()? {
        TransferFunction::Pq => Some(16),
        TransferFunction::Hlg => Some(18),
        _ => None,
    };
    let coded = coded.map(|curve| [*b"cicp", [0; 4], [9, curve, 0, 1]].concat());
    let text = |s: &str| -> Vec<u8> {
        let units: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut out = b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0cenUS".to_vec();
        out.extend((units.len() as u32).to_be_bytes());
        out.extend(28u32.to_be_bytes());
        out.extend(units);
        out
    };
    // Everything as under D50, as profiles have it.
    let d50 = bae_color::primaries::xy_to_xyz(white::D50);
    let adapt = Adaptation::Bradford.matrix(gamut.white, white::D50);
    let colors = bae_color::math::mul(&adapt, &gamut.rgb_to_xyz());
    let column = |i: usize| numbers(b"XYZ ", &[colors[0][i], colors[1][i], colors[2][i]]);
    let mut tags: Vec<(&[&[u8; 4]], Vec<u8>)> = vec![
        (&[b"desc"], text(name)),
        (&[b"cprt"], text("Public domain")),
        (&[b"wtpt"], numbers(b"XYZ ", &d50)),
        (&[b"chad"], numbers(b"sf32", &adapt.concat())),
        (&[b"rXYZ"], column(0)),
        (&[b"gXYZ"], column(1)),
        (&[b"bXYZ"], column(2)),
        (&[b"rTRC", b"gTRC", b"bTRC"], curve),
    ];
    let version = if coded.is_some() { 0x40 } else { 0x30 };
    tags.extend(coded.map(|tag| (&[b"cicp"][..], tag)));
    let count: usize = tags.iter().map(|(names, _)| names.len()).sum();
    let start = 128 + 4 + 12 * count;
    let (mut table, mut data) = ((count as u32).to_be_bytes().to_vec(), Vec::new());
    for (names, tag) in &tags {
        for name in *names {
            table.extend_from_slice(*name);
            table.extend(((start + data.len()) as u32).to_be_bytes());
            table.extend((tag.len() as u32).to_be_bytes());
        }
        data.extend(tag);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut out = vec![0; 128];
    out[..4].copy_from_slice(&((start + data.len()) as u32).to_be_bytes());
    out[8..10].copy_from_slice(&[4, version]);
    out[12..24].copy_from_slice(b"mntrRGB XYZ ");
    // Its date: 2026-01-01.
    out[24..30].copy_from_slice(&[7, 0xea, 0, 1, 0, 1]);
    out[36..40].copy_from_slice(b"acsp");
    let white: Vec<u8> = d50.iter().flat_map(|v| fixed(*v)).collect();
    out[68..80].copy_from_slice(&white);
    out.extend(table);
    out.extend(data);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_are_whole() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        let header: Vec<u8> = (0..128).collect();
        assert_eq!(profile_id(&base64(&header)).unwrap()[..3], [84, 85, 86]);
        for name in [
            "sRGB IEC61966-2.1",
            "HDTV (Rec. 709)",
            "Rec.709 Gamma 2.4",
            "Rec.2020 Gamma 2.4",
            "Rec.2100 PQ",
            "Rec.2100 HLG W100",
            "P3 D65 Gamma 2.4",
            "P3 D65 Gamma 2.6",
            "Adobe RGB (1998)",
            "image P3",
            "ProPhoto RGB",
            "ACEScg ACES Working Space AMPAS S-2014-004",
            "ACEScct",
        ] {
            let icc = made(name).unwrap();
            let word = |at: usize| u32::from_be_bytes(icc[at..at + 4].try_into().unwrap());
            assert_eq!(word(0) as usize, icc.len(), "{name}");
            // White is the sum of the colors.
            let column = |i: usize| {
                let at = word(132 + 12 * (4 + i) + 4) as usize + 8;
                [0, 4, 8].map(|k| f64::from(word(at + k) as i32) / 65536.0)
            };
            let (r, g, b) = (column(0), column(1), column(2));
            for (i, white) in [0.9642, 1.0, 0.8249].into_iter().enumerate() {
                assert!((r[i] + g[i] + b[i] - white).abs() < 1e-3, "{name}");
            }
        }
        assert_eq!(made("Kodak 2383 Theater Preview 2 (by Adobe)"), None);
    }
}

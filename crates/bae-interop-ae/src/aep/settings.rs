//! Settings of AE that BAE keeps for its files and does not go by: those of
//! File ▸ Project Settings and of Interpret Footage. They have the names AE's
//! scripts have for them, after `ae:`; one that is as AE sets it at first is
//! not kept (`tests/aep/build_settings.jsx` sets each).

use super::write::{flag, string, value};
use super::{Chunk, Fields, PrimTree, Value};
use bae_model::{FrameRate, Value::Enum};

/// What a byte says: on or off (no names), or one of these.
type Names = &'static [(u8, &'static str)];

/// Bytes of both project headers: the setting, where it is in `nhed` and in
/// `nnhd`, its values, AE's own.
const HEADERS: [(&str, usize, usize, Names, u8); 5] = [
    (
        "ae:footageTimecodeDisplayStartType",
        9,
        9,
        &[(0, "start_0"), (1, "use_source_media")],
        1,
    ),
    ("ae:framesUseFeetFrames", 11, 11, &[], 0),
    // The frames of a foot of film.
    (
        "ae:feetFramesFilmType",
        13,
        19,
        &[(16, "mm35"), (40, "mm16")],
        16,
    ),
    (
        "ae:framesCountType",
        14,
        20,
        &[(0, "start_0"), (1, "start_1"), (2, "timecode_conversion")],
        2,
    ),
    ("ae:transparencyGridThumbnails", 16, 25, &[], 0),
];

/// JSON after a mark: how colors are managed (OCIO, LUTs) and the display's
/// space. The working space is `color.rs`'s.
const TEXTS: [(&str, &[u8; 4], &str); 2] = [
    (
        "ae:colorManagement",
        b"pcms",
        r#"{"lutInterpolationMethod":1,"ocioConfigurationFile":"ACES 1.2"}"#,
    ),
    ("ae:displayColorSpace", b"pdvc", "{}"),
];

const GAMMA: &str = "ae:workingGamma";
const REFERRED: &str = "ae:compensateForSceneReferredProfiles";
const SAMPLE_RATE: &str = "ae:audioSampleRate";
/// Video Rendering and Effects, Use: AE has an id for each. AE's own is kept
/// whatever it is.
const GPU: &str = "ae:gpuAccelType";
/// AE 26.2.1 on a Mac. One in a project saved on Windows is
/// 7ee0ab59-822d-44cc-ac10-16279d041016: most likely CUDA, not checked.
const GPUS: [(&str, &str); 2] = [
    ("metal", "6ed1497e-17ad-4a5b-846f-52bb81e20104"),
    ("software", "f33089e2-1ede-47c1-8a9e-b232bb1cc1a4"),
];

/// Whether `attr` of `/project` is one of these.
pub(crate) fn is_kept(attr: &str) -> bool {
    HEADERS.iter().any(|h| h.0 == attr)
        || TEXTS.iter().any(|t| t.0 == attr)
        || [GAMMA, REFERRED, SAMPLE_RATE, GPU].contains(&attr)
}

fn read_byte(byte: u8, names: Names) -> Option<Value> {
    if names.is_empty() {
        return Some(Value::Bool(byte != 0));
    }
    let name = names.iter().find(|(b, _)| *b == byte)?.1;
    Some(Enum(name.to_owned()))
}

fn byte_of(v: &Value, names: Names) -> Option<u8> {
    if names.is_empty() {
        return v.as_bool().map(u8::from);
    }
    let name = v.as_str()?;
    Some(names.iter().find(|(_, n)| *n == name)?.0)
}

/// What a project has that is not as AE sets it at first, and its GPU.
pub(super) fn project(root: &[Chunk<'_>]) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let leaf = |id: &[u8; 4]| root.iter().find(|c| c.is(id)).map(|c| Fields(c.data));
    for (attr, _, at, names, usual) in HEADERS {
        let byte = leaf(b"nnhd").and_then(|h| h.u8(at));
        if let Some(v) = byte
            .filter(|b| *b != usual)
            .and_then(|b| read_byte(b, names))
        {
            out.push((attr, v));
        }
    }
    for (attr, mark, usual) in TEXTS {
        let text = root.iter().skip_while(|c| !c.is(mark)).nth(1);
        if let Some(text) = text.filter(|t| t.is(b"Utf8") && t.data != usual.as_bytes()) {
            let text = String::from_utf8_lossy(text.data).into_owned();
            out.push((attr, Value::String(text)));
        }
    }
    if leaf(b"dwga").is_none_or(|g| g.u8(0) == Some(0)) {
        out.push((GAMMA, Value::Float(2.2)));
    }
    if leaf(b"acer").is_some_and(|a| a.u8(0) == Some(0)) {
        out.push((REFERRED, Value::Bool(false)));
    }
    if let Some(rate) = leaf(b"adfr").and_then(|r| r.f64(0))
        && rate != 48000.
    {
        out.push((SAMPLE_RATE, Value::Float(rate)));
    }
    let gpu = root.iter().find(|c| c.is_list(b"gpuG"));
    let name = match gpu.and_then(|g| g.utf8()) {
        // As After Effects opens it ([`gpu`]).
        None => "software".to_owned(),
        Some(id) => match GPUS.iter().find(|g| g.1 == id) {
            Some(known) => known.0.to_owned(),
            None => id,
        },
    };
    out.push((GPU, Value::String(name)));
    out
}

/// The settings of `project` (`None`: it has no settings) in both headers.
pub(super) fn headers(project: Option<&PrimTree>, nhed: &mut [u8], nnhd: &mut [u8]) {
    for (attr, a, b, names, usual) in HEADERS {
        let set = project.and_then(|p| value(p, attr));
        let byte = set.and_then(|v| byte_of(v, names)).unwrap_or(usual);
        (nhed[a], nnhd[b]) = (byte, byte);
    }
}

/// The JSON to write after `mark`.
pub(super) fn text<'a>(project: Option<&'a PrimTree>, mark: &[u8; 4]) -> &'a str {
    let (attr, _, usual) = TEXTS.iter().find(|t| t.1 == mark).expect("a mark of these");
    project.and_then(|p| string(p, attr)).unwrap_or(usual)
}

/// Whether the working gamma is 2.4, not 2.2; there is no other.
pub(super) fn gamma_24(project: Option<&PrimTree>) -> Option<bool> {
    match project.and_then(|p| value(p, GAMMA)?.as_f64()) {
        None | Some(2.4) => Some(true),
        Some(2.2) => Some(false),
        Some(_) => None,
    }
}

pub(super) fn scene_referred(project: Option<&PrimTree>) -> bool {
    project.is_none_or(|p| flag(p, REFERRED, true))
}

pub(super) fn sample_rate(project: Option<&PrimTree>) -> f64 {
    let rate = project.and_then(|p| value(p, SAMPLE_RATE)?.as_f64());
    rate.unwrap_or(48000.)
}

/// The id of the GPU to use. Without one a project is for Mercury Software
/// Only, whatever the user has AE set to (AE 26.2.1): a new one is for Metal,
/// on Windows, where AE has no Metal, without one until its id is known.
pub(super) fn gpu(project: Option<&PrimTree>) -> Option<&str> {
    gpu_on(project, cfg!(windows))
}

fn gpu_on(project: Option<&PrimTree>, windows: bool) -> Option<&str> {
    let name = match project.and_then(|p| string(p, GPU)) {
        None if windows => return None,
        None => "metal",
        Some(name) => name,
    };
    let known = GPUS.iter().find(|g| g.0 == name);
    Some(known.map_or(name, |g| g.1))
}

// ------------------------------------------------------------ footage

const FIELDS: &str = "ae:fieldSeparationType";
const FINE_FIELDS: &str = "ae:highQualityFieldSeparation";
const PULLDOWN: &str = "ae:removePulldown";
/// The rate the file has, where another is assumed (`footage.interpret`).
pub(super) const FILE_RATE: &str = "file:frame_rate";

const PULLDOWNS: [&str; 10] = [
    "wssww",
    "sswww",
    "swwws",
    "wwwss",
    "wwssw",
    "wwwsw_24p_advance",
    "wwsww_24p_advance",
    "wswww_24p_advance",
    "swwww_24p_advance",
    "wwwws_24p_advance",
];

/// Interpret Footage's fields and pulldown, of a footage record (`sspc`).
pub(super) fn footage(sspc: &Fields<'_>) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let mut token = |attr, name: &str| out.push((attr, Enum(name.to_owned())));
    if sspc.u8(83) == Some(1) {
        let lower = sspc.u8(87) == Some(1);
        token(
            FIELDS,
            if lower {
                "lower_field_first"
            } else {
                "upper_field_first"
            },
        );
        let phase = sspc.u32(144).and_then(|p| (p as usize).checked_sub(1));
        if let Some(name) = phase.and_then(|p| PULLDOWNS.get(p)) {
            token(PULLDOWN, name);
        }
        if sspc.bit(159, 0) {
            out.push((FINE_FIELDS, Value::Bool(true)));
        }
    }
    out
}

/// The rate a movie is shown at, where another than the file's (`native`) is
/// assumed or its pulldown is removed.
pub(super) fn assumed_rate(sspc: &Fields<'_>, native: f64) -> Option<f64> {
    let shown = f64::from(sspc.u32(152)?) / 65536.;
    let assumed = sspc.u32(148).is_some_and(|r| r != 0);
    (shown > 0. && (assumed || (shown - native).abs() > 1e-3)).then_some(shown)
}

/// The same into the record of footage item `t`, which has pictures; `movie`:
/// with a rate of its own.
pub(super) fn interpret(t: &PrimTree, movie: bool, sspc: &mut [u8]) {
    if let Some(first) = string(t, FIELDS) {
        sspc[83] = 1;
        sspc[87] = u8::from(first == "lower_field_first");
    }
    if flag(t, FINE_FIELDS, false) {
        sspc[159] |= 1;
    }
    // AE does not open a file with a phase and without the rates ("zero
    // denominator").
    let Some(file) = file_rate(t).filter(|_| movie) else {
        return;
    };
    let phase = PULLDOWNS
        .iter()
        .position(|p| Some(*p) == string(t, PULLDOWN));
    let shown = match value(t, "frame_rate") {
        Some(Value::FrameRate(shown)) if value(t, FILE_RATE).is_some() => shown.as_f64(),
        // Without the pulldown four frames of five are left.
        _ if phase.is_some() => file.as_f64() * 0.8,
        _ => return,
    };
    let assumed = if phase.is_some() { shown * 1.25 } else { shown };
    let mut word = |at: usize, n: u32| sspc[at..at + 4].copy_from_slice(&n.to_be_bytes());
    word(144, phase.map_or(0, |p| p as u32 + 1));
    word(148, (assumed * 65536.).round() as u32);
    word(152, (shown * 65536.).round() as u32);
}

/// The rate of footage item `t`'s file.
pub(super) fn file_rate(t: &PrimTree) -> Option<FrameRate> {
    let of = |attr| match value(t, attr) {
        Some(Value::FrameRate(rate)) => Some(*rate),
        _ => None,
    };
    // A sequence has none: what is assumed is its rate.
    of(FILE_RATE)
        .filter(|_| string(t, "kind") != Some("sequence"))
        .or_else(|| of("frame_rate"))
}

// ------------------------------------------------------------ guides

/// The guides (`Gide`) of an item or a layer of this size, as BAE has them:
/// 0 (horizontal) or 1 (vertical) and the place in pixels, each.
pub(super) fn guides(of: &Chunk<'_>, size: (u32, u32)) -> Option<Value> {
    let list = of.list_child(b"Gide")?.list_child(b"list")?;
    let mut out = Vec::new();
    for g in list.child(b"ldat")?.data.as_chunks::<16>().0 {
        let g = Fields(g);
        let vertical = g.u32(0)? == 1;
        let across = f64::from(if vertical { size.0 } else { size.1 });
        // Pixels, or percent of the size.
        let unit = if g.u32(4)? == 1 { across / 100. } else { 1. };
        out.extend([f64::from(u8::from(vertical)), g.f64(8)? * unit]);
    }
    (!out.is_empty()).then_some(Value::FloatList(out))
}

/// The records of `guides`.
pub(super) fn guide_records(guides: Option<&Value>) -> Vec<u8> {
    let Some(Value::FloatList(list)) = guides else {
        return Vec::new();
    };
    let record = |g: &[f64; 2]| {
        let vertical = u32::from(g[0] == 1.).to_be_bytes();
        [&vertical[..], &[0; 4], &g[1].to_be_bytes()].concat()
    };
    list.as_chunks().0.iter().flat_map(record).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_without_the_id_of_a_gpu_does_without() {
        let software = Value::String("software".into());
        assert!(project(&[]).contains(&(GPU, software)));
    }

    #[test]
    fn a_new_project_is_for_metal_and_aes_own_for_what_it_was() {
        let ids = |project: Option<&PrimTree>| {
            [false, true].map(|windows| gpu_on(project, windows).map(str::to_owned))
        };
        let metal = GPUS[0].1.to_owned();
        assert_eq!(ids(None), [Some(metal.clone()), None]);
        let kept = |name: &str| {
            let mut spec = bae_model::PrimSpec::def(bae_model::PrimType::PROJECT);
            super::super::set(&mut spec, GPU, Value::String(name.to_owned()));
            PrimTree {
                name: "project".into(),
                spec,
                children: Vec::new(),
            }
        };
        for (name, id) in [
            ("metal", GPUS[0].1),
            ("software", GPUS[1].1),
            ("7ee0", "7ee0"),
        ] {
            let id = Some(id.to_owned());
            assert_eq!(ids(Some(&kept(name))), [id.clone(), id]);
        }
    }
}

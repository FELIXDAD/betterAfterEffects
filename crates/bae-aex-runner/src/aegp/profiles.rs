//! Colour profiles as plug-ins get them of the PF Color Settings suite: the project's
//! working space, and those they make of an ICC profile of their own.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use after_effects_sys as ae;
use bae_aex_host::ipc::{ToneCurve, WorkingColors};

use super::comp::id_of;
use super::script::{idle_comp, new_block, utf16_handle};
use super::{bad, draws, fresh, idle, locked, ok, script};
use crate::host::{When, running};

/// What AE (26.2.1) says a new project without a working space works in.
fn rec709() -> WorkingColors {
    WorkingColors {
        name: "Rec.709 Gamma 2.4".into(),
        colorants: [
            [0.4360747, 0.2225045, 0.0139322],
            [0.3850649, 0.7168786, 0.0971045],
            [0.1430804, 0.0606169, 0.7141733],
        ],
        curve: ToneCurve::Power(2.4),
    }
}

/// What a profile handle is.
struct Profile {
    name: String,
    gamma: f32,
    rgb: bool,
    made: Made,
}

enum Made {
    Colors(WorkingColors),
    Icc(Vec<u8>),
}

/// The profiles given out and not disposed of.
static LIVE: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

fn give(profile: Profile, out: &mut ae::AEGP_ColorProfileP) {
    let made = Box::into_raw(Box::new(profile));
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    live.get_or_insert_default().insert(made as usize);
    *out = made.cast();
}

/// The profile of a handle the runner gave out.
fn of<'a>(profile: ae::AEGP_ConstColorProfileP) -> Option<&'a Profile> {
    let live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let known = live.as_ref()?.contains(&(profile as usize));
    // SAFETY: it is one of ours, and lives until it is disposed of.
    known.then(|| unsafe { &*profile.cast::<Profile>() })
}

/// The gamma AE says a curve has about. Of 2.4 it is this number and no other: Deep Glow 2
/// draws with it.
fn gamma(curve: &ToneCurve) -> f32 {
    match curve {
        ToneCurve::Power(g) if (g - 2.4).abs() < 1e-4 => 2.399_993_7,
        ToneCurve::Power(g) => *g as f32,
        ToneCurve::Srgb => 2.2,
        ToneCurve::Points(points) => {
            let half = points.get(points.len() / 2).copied().unwrap_or(0);
            let at = (points.len() / 2) as f64 / (points.len().max(2) - 1) as f64;
            ((f64::from(half) / 65535.0).max(1e-6).ln() / at.ln()) as f32
        }
    }
}

/// AEGP_GetNewWorkingSpaceColorProfile.
pub(super) unsafe extern "C" fn working(
    _: ae::AEGP_PluginID,
    comp: ae::AEGP_CompH,
    profile: *mut ae::AEGP_ColorProfileP,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { fresh(profile) }) else {
        return bad();
    };
    *out = std::ptr::null_mut();
    let (known, linear) = if script::item_id(comp.cast()).is_some() {
        (idle_comp().and_then(|c| c.colors), false)
    } else {
        // SAFETY: a comp handle of a frame is its `When`.
        let Some(when) = (unsafe { comp.cast::<When>().as_ref() }) else {
            return bad();
        };
        // SAFETY: called while the plug-in runs a command.
        let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
        // (AE's profile of an OCIO project is that of Rec. 709, whatever it works in.)
        let ocio = frame.is_some_and(|f| f.ocio.is_some());
        let colors = frame.and_then(|f| f.comp_info.as_ref()?.colors.clone());
        (colors, when.linear && !ocio)
    };
    let linear = linear && known.is_none();
    let mut colors = known.unwrap_or_else(rec709);
    if linear {
        colors.curve = ToneCurve::Power(1.0);
    }
    let profile = Profile {
        name: colors.name.clone(),
        gamma: gamma(&colors.curve),
        rgb: true,
        made: Made::Colors(colors),
    };
    give(profile, out);
    ok()
}

/// AEGPD_GetWorkingColorSpaceId: 16 bytes, all 0 where the project has no working space (AE
/// 26.2.1), else others for each.
pub(super) unsafe extern "C" fn space_id(_: ae::AEGP_PluginID, out: ae::AEGP_GuidP) -> ae::A_Err {
    if out.is_null() {
        return bad();
    }
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    let colors = match frame {
        Some(frame) => frame.comp_info.as_ref().and_then(|c| c.colors.clone()),
        None => idle_comp().and_then(|c| c.colors),
    };
    let id = colors.map(|colors| super::hash::mix([0; 4], &written(&colors)));
    let id = ae::AEGP_GUID {
        bytes: id.unwrap_or_default(),
    };
    // SAFETY: the plug-in's room for one.
    unsafe { out.cast::<ae::AEGP_GUID>().write_unaligned(id) };
    ok()
}

/// AEGP_DisposeColorProfile.
pub(super) unsafe extern "C" fn dispose(profile: ae::AEGP_ColorProfileP) -> ae::A_Err {
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    if live.as_mut().is_some_and(|l| l.remove(&(profile as usize))) {
        // SAFETY: made by `give`, and no longer known.
        drop(unsafe { Box::from_raw(profile.cast::<Profile>()) });
        return ok();
    }
    bad()
}

/// AEGP_GetColorProfileApproximateGamma.
pub(super) unsafe extern "C" fn approximate_gamma(
    profile: ae::AEGP_ConstColorProfileP,
    out: *mut ae::A_FpShort,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (of(profile), unsafe { fresh(out) }) {
        (Some(p), Some(out)) => {
            *out = p.gamma;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_IsRGBColorProfile.
pub(super) unsafe extern "C" fn is_rgb(
    profile: ae::AEGP_ConstColorProfileP,
    out: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (of(profile), unsafe { fresh(out) }) {
        (Some(p), Some(out)) => {
            *out = p.rgb.into();
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewColorProfileDescription: its name, UTF-16.
pub(super) unsafe extern "C" fn description(
    _: ae::AEGP_PluginID,
    profile: ae::AEGP_ConstColorProfileP,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (of(profile), unsafe { fresh(out) }) {
        (Some(p), Some(out)) => {
            *out = utf16_handle(&p.name);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewICCProfileFromColorProfile: the file.
pub(super) unsafe extern "C" fn to_icc(
    _: ae::AEGP_PluginID,
    profile: ae::AEGP_ConstColorProfileP,
    out: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (of(profile), unsafe { fresh(out) }) {
        (Some(p), Some(out)) => {
            *out = new_block(match &p.made {
                Made::Colors(colors) => written(colors),
                Made::Icc(bytes) => bytes.clone(),
            });
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetNewColorProfileFromICCProfile.
pub(super) unsafe extern "C" fn from_icc(
    _: ae::AEGP_PluginID,
    size: ae::A_long,
    data: *const c_void,
    out: *mut ae::AEGP_ColorProfileP,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let Some(out) = (unsafe { fresh(out) }) else {
        return bad();
    };
    *out = std::ptr::null_mut();
    if data.is_null() || size <= 0 {
        return bad();
    }
    // SAFETY: the plug-in's profile of `size` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size as usize) };
    match read(bytes) {
        Some(profile) => {
            give(profile, out);
            ok()
        }
        None => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
    }
}

/// AEGP_SetWorkingColorSpace: the space of that name, where BAE has it.
pub(super) unsafe extern "C" fn set_working(
    _: ae::AEGP_PluginID,
    comp: ae::AEGP_CompH,
    profile: ae::AEGP_ConstColorProfileP,
) -> ae::A_Err {
    if draws() {
        return locked();
    }
    let (Some(id), Some(p)) = (id_of(comp), of(profile)) else {
        return bad();
    };
    // (BAE names the linear one of a space so: [`WorkingColors::name`].)
    let (name, linear) = match p.name.strip_suffix(" (Linear)") {
        Some(name) => (name, true),
        None => (p.name.as_str(), false),
    };
    let body = format!(
        "var p = app.project, n = {}, all = p.listColorProfiles(); \
         for (var i = 0; i < all.length; i++) if (all[i] === n) {{ p.workingSpace = n; \
         p.linearizeWorkingSpace = {linear}; return 'set'; }} return '';",
        idle::quoted(name)
    );
    match idle::on_comp(id, &body) {
        Ok(set) if set == "set" => ok(),
        Ok(_) => crate::gaps::refused(ae::A_Err_GENERIC as ae::A_Err),
        Err(e) => e,
    }
}

// ---------------------------------------------------------------- ICC

/// A number of a profile: 16 bits after the point.
fn fixed(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

/// `colors` as an ICC profile (version 2.1, a display's: matrix and curves).
fn written(colors: &WorkingColors) -> Vec<u8> {
    let xyz = |v: [f64; 3]| {
        let mut tag = b"XYZ \0\0\0\0".to_vec();
        tag.extend(v.into_iter().flat_map(fixed));
        tag
    };
    let ascii: String = colors
        .name
        .chars()
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect();
    let mut name = b"desc\0\0\0\0".to_vec();
    name.extend((ascii.len() as u32 + 1).to_be_bytes());
    name.extend(ascii.as_bytes());
    // (The same in Unicode and in a Macintosh's: none.)
    name.extend([0; 1 + 4 + 4 + 2 + 1 + 67]);
    let steps = |light: &dyn Fn(f64) -> f64| {
        let at = |i| (light(f64::from(i) / 1023.0) * 65535.0).round() as u16;
        (0..1024).map(at).collect()
    };
    let points: Vec<u16> = match &colors.curve {
        ToneCurve::Power(g) if (g - 1.0).abs() < 1e-9 => Vec::new(),
        ToneCurve::Power(g) if (g * 256.0).fract() == 0.0 => vec![(g * 256.0) as u16],
        // (A power has 8 bits after its point: 2.4 is none.)
        ToneCurve::Power(g) => steps(&|v| v.powf(*g)),
        ToneCurve::Points(points) => points.clone(),
        ToneCurve::Srgb => steps(&srgb_light),
    };
    let mut curve = b"curv\0\0\0\0".to_vec();
    curve.extend((points.len() as u32).to_be_bytes());
    curve.extend(points.iter().flat_map(|p| p.to_be_bytes()));
    let [red, green, blue] = colors.colorants;
    let tags: [(&[u8; 4], Vec<u8>); 7] = [
        (b"desc", name),
        (b"cprt", b"text\0\0\0\0No copyright\0".to_vec()),
        (b"wtpt", xyz(D50)),
        (b"rXYZ", xyz(red)),
        (b"gXYZ", xyz(green)),
        (b"bXYZ", xyz(blue)),
        (b"rTRC", curve),
    ];
    // The three curves are one.
    let count = tags.len() + 2;
    let mut table = (count as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let start = 128 + 4 + 12 * count;
    let mut entry = |tag: &[u8; 4], at: usize, size: usize| {
        table.extend(tag);
        table.extend((at as u32).to_be_bytes());
        table.extend((size as u32).to_be_bytes());
    };
    for (tag, bytes) in &tags {
        let at = start + data.len();
        entry(tag, at, bytes.len());
        if *tag == b"rTRC" {
            entry(b"gTRC", at, bytes.len());
            entry(b"bTRC", at, bytes.len());
        }
        data.extend(bytes);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut all = vec![0; 128];
    all[..4].copy_from_slice(&((start + data.len()) as u32).to_be_bytes());
    all[8..12].copy_from_slice(&[2, 0x10, 0, 0]);
    all[12..24].copy_from_slice(b"mntrRGB XYZ ");
    // (A date: 1 January 2000.)
    all[24..36].copy_from_slice(&[7, 0xd0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    all[36..40].copy_from_slice(b"acsp");
    for (i, v) in D50.into_iter().enumerate() {
        all[68 + 4 * i..72 + 4 * i].copy_from_slice(&fixed(v));
    }
    all.extend(table);
    all.extend(data);
    all
}

const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

fn srgb_light(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn number(d: &[u8], at: usize) -> Option<usize> {
    let four: [u8; 4] = d.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(four) as usize)
}

/// The numbers of 16 bits in `d`.
fn numbers(d: &[u8]) -> Vec<u16> {
    let pairs = d.as_chunks::<2>().0.iter();
    pairs.map(|b| u16::from_be_bytes(*b)).collect()
}

/// What the ICC profile `d` is; `None`: it is none.
fn read(d: &[u8]) -> Option<Profile> {
    if d.get(36..40)? != b"acsp" || number(d, 0)? > d.len() {
        return None;
    }
    let tag = |name: &[u8; 4]| {
        (0..number(d, 128)?.min(200)).find_map(|i| {
            let entry = 132 + 12 * i;
            if d.get(entry..entry + 4)? != name {
                return None;
            }
            let (at, size) = (number(d, entry + 4)?, number(d, entry + 8)?);
            d.get(at..at.checked_add(size)?)
        })
    };
    let rgb = d.get(16..20)? == b"RGB ";
    let curve = tag(b"rTRC").or_else(|| tag(b"kTRC"));
    Some(Profile {
        name: tag(b"desc").and_then(name_of).unwrap_or_default(),
        gamma: curve.and_then(curve_of).map_or(1.0, |c| gamma(&c)),
        rgb,
        made: Made::Icc(d.to_vec()),
    })
}

/// The text of a `desc` tag, of version 2 or 4.
fn name_of(tag: &[u8]) -> Option<String> {
    match tag.get(..4)? {
        b"desc" => {
            let text = tag.get(12..12 + number(tag, 8)?)?;
            let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
            Some(String::from_utf8_lossy(&text[..end]).into_owned())
        }
        b"mluc" => {
            let (size, at) = (number(tag, 20)?, number(tag, 24)?);
            let units = numbers(tag.get(at..at.checked_add(size)?)?);
            Some(String::from_utf16_lossy(&units))
        }
        _ => None,
    }
}

fn curve_of(tag: &[u8]) -> Option<ToneCurve> {
    match tag.get(..4)? {
        b"curv" => {
            let points = numbers(tag.get(12..12 + 2 * number(tag, 8)?)?);
            Some(match points[..] {
                [] => ToneCurve::Power(1.0),
                [g] => ToneCurve::Power(f64::from(g) / 256.0),
                _ if is_srgb(&points) => ToneCurve::Srgb,
                _ => ToneCurve::Points(points),
            })
        }
        // (A power, alone or with a straight part below: what is told of it is its power.)
        b"para" => Some(ToneCurve::Power(number(tag, 12)? as f64 / 65536.0)),
        _ => None,
    }
}

fn is_srgb(points: &[u16]) -> bool {
    let last = (points.len() - 1) as f64;
    let mut each = points.iter().enumerate();
    each.all(|(i, p)| (srgb_light(i as f64 / last) - f64::from(*p) / 65535.0).abs() < 0.002)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile that is written is read as what it was.
    #[test]
    fn a_profile_and_back() {
        let table = (0..256u32).map(|i| (i * i) as u16);
        for (curve, want) in [
            (ToneCurve::Srgb, 2.2),
            (ToneCurve::Power(1.0), 1.0),
            (ToneCurve::Power(1.8), 1.8),
            (ToneCurve::Points(table.collect()), 2.0),
        ] {
            let colors = WorkingColors { curve, ..rec709() };
            let bytes = written(&colors);
            assert_eq!(number(&bytes, 0), Some(bytes.len()));
            let back = read(&bytes).unwrap();
            assert_eq!((back.name.as_str(), back.rgb), ("Rec.709 Gamma 2.4", true));
            assert!((back.gamma - want).abs() < 0.02, "{} {want}", back.gamma);
        }
        // To the last bit: a plug-in's picture goes by it.
        assert_eq!(gamma(&rec709().curve), 2.399_993_7);
        assert!(read(&[0; 128]).is_none());
        assert!(read(b"acsp").is_none());
    }

    /// A handle is known until it is disposed of, once.
    #[test]
    fn handles_are_disposed_of_once() {
        let bytes = written(&rec709());
        let mut p = std::ptr::null_mut();
        // SAFETY: live bytes and locals.
        unsafe {
            let size = bytes.len() as ae::A_long;
            assert_eq!(from_icc(1, size, bytes.as_ptr().cast(), &mut p), ok());
            let mut is = 7;
            assert_eq!(is_rgb(p, &mut is), ok());
            assert_eq!(is, 1);
            assert_eq!(dispose(p), ok());
            assert_ne!(dispose(p), ok());
            assert_ne!(is_rgb(p, &mut is), ok());
        }
    }
}

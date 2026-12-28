//! Reading After Effects project files (`.aep`) directly, without AE and its
//! export script. The file is RIFX (big-endian RIFF); the layouts below were
//! worked out against AE 26.2.1 projects and their export-script output
//! (`tests/aep/`), with the public reverse-engineering notes of py-aep and
//! lottie-docs as hints.
//!
//! The result is an ordinary interchange document ([`Interchange`]), so the
//! import, its mapping and its report are the same as for exported files.
//! Read so far: the project tree (folders, comps, solids, footage files),
//! comp settings, layers (kind, name, source, parent, times, stretch,
//! switches, blend mode, track matte, quality, label) and the Transform
//! properties with their keyframes (values, interpolation, eases, spatial
//! tangents, roving, labels), text (Source Text with character and
//! paragraph styles and runs, box text, keys; the text path and its
//! options, More Options;
//! animators with their range, wiggly and expression selectors), shape
//! layer contents (groups, paths, rectangles, ellipses, stars, fills,
//! strokes, gradients with their colors, operators), markers, time remapping, camera, light,
//! audio and material options, masks
//! (paths, modes, settings, feather,
//! opacity, expansion, keys), and effects (instances, names, switches,
//! parameter values and keyframes, layer parameters, expressions) and paint
//! strokes. What is not read yet (gradient midpoints, other effects' custom data …) is listed in the report, never guessed.

use bae_model::ColdSort as _;
use std::collections::{HashMap, HashSet};

use bae_model::art_layer::ArtLayer;
use bae_model::gradient::{GradientColors, MIDPOINT_RANGE};
use bae_model::{
    AttrSpec, BezierPath, Ease, Expression, FrameRate, Interpolation, Keyframe, KeyframeFlags,
    PrimSpec, PrimTree, PrimType, Specifier, Time, Value,
};

use crate::Error;
use crate::format::{Generator, Interchange, ReportItem, Source};

mod write;
pub use write::illustrator_text_data;
/// The number of the animation a layer of a 3D model plays (1 is the first),
/// in the interchange.
pub(crate) const MODEL_ANIMATION: &str = "ae:modelAnimation";

pub(crate) use write::is_model;
pub use write::{
    EffectDefs, NotWritable, Unwritable, encode, encode_edits, missing_ae_params, unread,
    unwritable, with_ids, without_unwritable,
};
pub(crate) mod arbitrary_map;
mod color;
pub use bae_color::ocio::base64;
pub use color::made as color_profile;
mod default_camera;
mod ffx;
mod ffx_write;
mod font_records;
mod footage_colors;
mod found;
mod legacy;
mod liquify;
pub(crate) mod lumetri;
mod open_comps;
mod paint;
mod pard;
mod path_names;
pub(crate) mod profiles;
mod puppet;
mod settings;
mod shown;
mod trackers;
mod update;
mod verify;
mod versions;
use crate::import::{sanitize, unique_name};
use crate::mapping::mesh;
use crate::names;
pub use ffx::{
    Ffx, FfxContent, FfxEffect, FfxProperty, FfxStyle, PER_CHAR_3D, PRESET_LAYER, ffx_effect,
    is_ffx, read_ffx,
};
pub use ffx_write::{FfxPart, write_ffx};
pub use font_records::{FontRecord, FontRecords, plainly_named_texts, with_font_records};
pub use found::FoundFootage;
pub use lumetri::place_luts;
pub use open_comps::{OpenComps, comp_in_file, open_comps, with_open_comps};
pub use pard::is_pseudo;
pub use update::{mended, patch, save_aep};
pub use verify::{Missing, ReadBack, missing};
pub use versions::{Newer, NotThere, Older, current, for_older, older};

/// AE's internal blend modes (the SDK's `PF_TransferMode`), as interchange tokens.
const BLEND_MODES: &[(u8, &str)] = &[
    (2, "normal"),
    (3, "dissolve"),
    (4, "add"),
    (5, "multiply"),
    (6, "screen"),
    (7, "overlay"),
    (8, "soft_light"),
    (9, "hard_light"),
    (10, "darken"),
    (11, "lighten"),
    (12, "classic_difference"),
    (13, "hue"),
    (14, "saturation"),
    (15, "color"),
    (16, "luminosity"),
    (17, "stencil_alpha"),
    (18, "stencil_luma"),
    (19, "silhouette_alpha"),
    (20, "silhouette_luma"),
    (21, "luminescent_premul"),
    (22, "alpha_add"),
    (23, "classic_color_dodge"),
    (24, "classic_color_burn"),
    (25, "exclusion"),
    (26, "difference"),
    (27, "color_dodge"),
    (28, "color_burn"),
    (29, "linear_dodge"),
    (30, "linear_burn"),
    (31, "linear_light"),
    (32, "vivid_light"),
    (33, "pin_light"),
    (34, "hard_mix"),
    (35, "lighter_color"),
    (36, "darker_color"),
    (37, "subtract"),
    (38, "divide"),
];

const TRACK_MATTES: &[&str] = &["none", "alpha", "alpha_inverted", "luma", "luma_inverted"];
const QUALITIES: &[&str] = &["wireframe", "draft", "best"];
/// Light types by their number in a light layer's `ldta` (byte 139).
const LIGHT_TYPES: &[&str] = &["parallel", "spot", "point", "ambient", "environment"];
/// Auto-Orient ▸ Orient Each Character Independently.
const LETTERS_ORIENT: &str = "characters_toward_camera";

/// Properties AE stores as a fraction of what it shows (100 % = 1.0).
const PERCENT_AS_FRACTION: &[&str] = &["ADBE Scale", "ADBE Opacity"];

/// The Transform properties read so far, with AE's value when the file
/// leaves them out (it only writes properties that differ from it).
const TRANSFORM: &[&str] = &[
    "ADBE Anchor Point",
    "ADBE Position",
    "ADBE Position_0",
    "ADBE Position_1",
    "ADBE Position_2",
    "ADBE Scale",
    "ADBE Orientation",
    "ADBE Rotate X",
    "ADBE Rotate Y",
    "ADBE Rotate Z",
    "ADBE Opacity",
];

/// AE's id of a mask, on the masks whose place it is not (one before it was
/// deleted): text paths and effects name masks by it.
const MASK_ID: &str = "ae:mask_id";

/// Layer property groups read the way the export script names them (only
/// what differs from AE's defaults is in the file).
const OPTION_GROUPS: &[&str] = &[
    "ADBE Camera Options Group",
    "ADBE Light Options Group",
    "ADBE Audio Group",
    "ADBE Material Options Group",
    "ADBE Extrsn Options Group",
    "ADBE Plane Options Group",
    LAYER_STYLES,
];

/// A layer's Layer Styles group (`PropContext::layer_styles`).
pub(crate) const LAYER_STYLES: &str = "ADBE Layer Styles";

/// The report's words for what is not read yet (translated by the UI).
const NOT_READ_YET: &str =
    "not read from .aep files yet: export the project with the BAE script to bring it over";

// ---------------------------------------------------------------- RIFX

/// One chunk: a leaf with data, or a `LIST` with its type and children.
#[derive(Clone, Debug)]
struct Chunk<'a> {
    id: [u8; 4],
    list: Option<[u8; 4]>,
    data: &'a [u8],
    children: Vec<Chunk<'a>>,
}

impl<'a> Chunk<'a> {
    fn is(&self, id: &[u8; 4]) -> bool {
        &self.id == id
    }
    fn is_list(&self, ty: &[u8; 4]) -> bool {
        self.list.as_ref() == Some(ty)
    }
    fn child(&self, id: &[u8; 4]) -> Option<&Chunk<'a>> {
        self.children.iter().find(|c| c.is(id))
    }
    fn list_child(&self, ty: &[u8; 4]) -> Option<&Chunk<'a>> {
        self.children.iter().find(|c| c.is_list(ty))
    }
    /// The first `Utf8` child as text.
    fn utf8(&self) -> Option<String> {
        self.child(b"Utf8")
            .map(|c| String::from_utf8_lossy(c.data).into_owned())
    }
    /// The list after `tdmn` `mn` in a property group.
    fn group_item(&self, mn: &str) -> Option<&Chunk<'a>> {
        let at = self
            .children
            .iter()
            .position(|c| c.is(b"tdmn") && Fields(c.data).cstr(0, c.data.len()) == mn)?;
        self.children.get(at + 1).filter(|c| c.list.is_some())
    }
}

/// A string kept as a `Utf8` chunk inside a leaf (`fnam`, `tdsn`).
fn nested_utf8(data: &[u8]) -> Option<String> {
    if data.get(0..4)? != b"Utf8" {
        return None;
    }
    let n = Fields(data).u32(4)? as usize;
    Some(String::from_utf8_lossy(data.get(8..8 + n)?).into_owned())
}

fn format_error(what: impl Into<String>) -> Error {
    Error::Format(format!(".aep: {}", what.into()))
}

/// So many lists are read inside each other: folders in the Project panel are two each. (A file that
/// is broken could say more than there is stack for.)
const DEEPEST: usize = 512;
/// So many folders, and what is in the last one, are fewer lists than that.
const DEEPEST_FOLDER: u32 = 240;

/// Chunks in `data`; LIST bodies are read recursively (but `btdk`, which is
/// raw data).
fn parse_chunks(data: &[u8], depth: usize) -> Result<Vec<Chunk<'_>>, Error> {
    if depth > DEEPEST {
        return Err(format_error("chunks nested too deep"));
    }
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let id: [u8; 4] = data[at..at + 4].try_into().expect("4 bytes");
        let len = u32::from_be_bytes(data[at + 4..at + 8].try_into().expect("4 bytes")) as usize;
        let start = at + 8;
        let end = start
            .checked_add(len)
            .filter(|e| *e <= data.len())
            .ok_or_else(|| format_error(format!("chunk {} runs past its parent", show_id(&id))))?;
        let body = &data[start..end];
        let chunk = if &id == b"LIST" && body.len() >= 4 {
            let ty: [u8; 4] = body[..4].try_into().expect("4 bytes");
            let children = if &ty == b"btdk" {
                Vec::new()
            } else {
                parse_chunks(&body[4..], depth + 1)?
            };
            Chunk {
                id,
                list: Some(ty),
                data: &body[4..],
                children,
            }
        } else {
            Chunk {
                id,
                list: None,
                data: body,
                children: Vec::new(),
            }
        };
        out.push(chunk);
        at = end + (len & 1);
    }
    Ok(out)
}

fn show_id(id: &[u8; 4]) -> String {
    String::from_utf8_lossy(id).trim_end().to_owned()
}

/// The attribute an effect keeps one of its Compositing Options in
/// (`ADBE Effect Mask Opacity`: Effect Opacity; `ADBE Force CPU GPU`).
pub fn compositing_attr(match_name: &str) -> String {
    names::encode_names(&["ADBE Effect Built In Params", match_name])
}

/// Whether `attr` is one of an effect's Compositing Options.
pub fn is_compositing_attr(attr: &str) -> bool {
    ["ADBE Effect Mask Opacity", "ADBE Force CPU GPU"]
        .iter()
        .any(|m| attr == compositing_attr(m))
}

/// Whether `bytes` look like an `.aep` file.
pub fn is_aep(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFX" && &bytes[8..12] == b"Egg!"
}

// ---------------------------------------------------------------- readers

/// Big-endian fields of a chunk's data; out of range reads give `None`.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn u8(&self, at: usize) -> Option<u8> {
        self.0.get(at).copied()
    }
    fn u16(&self, at: usize) -> Option<u16> {
        Some(u16::from_be_bytes(self.0.get(at..at + 2)?.try_into().ok()?))
    }
    fn u32(&self, at: usize) -> Option<u32> {
        Some(u32::from_be_bytes(self.0.get(at..at + 4)?.try_into().ok()?))
    }
    fn i32(&self, at: usize) -> Option<i32> {
        Some(i32::from_be_bytes(self.0.get(at..at + 4)?.try_into().ok()?))
    }
    fn f32(&self, at: usize) -> Option<f32> {
        Some(f32::from_be_bytes(self.0.get(at..at + 4)?.try_into().ok()?))
    }
    fn f64(&self, at: usize) -> Option<f64> {
        Some(f64::from_be_bytes(self.0.get(at..at + 8)?.try_into().ok()?))
    }
    fn bit(&self, at: usize, bit: u8) -> bool {
        self.u8(at).is_some_and(|b| b & (1 << bit) != 0)
    }
    /// A fraction `dividend / divisor` (0 when the divisor is 0).
    fn ratio(&self, at: usize, divisor_at: usize) -> Option<f64> {
        let d = self.u32(divisor_at)?;
        Some(if d == 0 {
            0.0
        } else {
            f64::from(self.i32(at)?) / f64::from(d)
        })
    }
    /// A NUL-terminated string.
    fn cstr(&self, at: usize, len: usize) -> String {
        let bytes = self.0.get(at..(at + len).min(self.0.len())).unwrap_or(&[]);
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }
}

fn time(seconds: f64) -> Value {
    Value::Time(Time(
        (seconds * Time::FLICKS_PER_SECOND as f64).round() as i64
    ))
}

/// Marks a property whose Constrain Proportions chain (Scale, Size) is off:
/// `<property>#unlinked` (the importer maps it to `<attr>_unlinked`).
pub(crate) const UNLINKED: &str = "#unlinked";

/// A property's chain is off: `tdsb` bit 13.
fn unlinked(tdbs: &Chunk<'_>) -> bool {
    tdbs.child(b"tdsb")
        .and_then(|sb| Fields(sb.data).u32(0))
        .is_some_and(|f| f & 0x2000 != 0)
}

fn set(spec: &mut PrimSpec, attr: &str, value: Value) {
    spec.attrs
        .insert(attr.to_owned().into(), AttrSpec::with_value(value));
}

fn container(name: &str, children: Vec<PrimTree>) -> PrimTree {
    PrimTree {
        name: name.to_owned(),
        spec: PrimSpec {
            specifier: Specifier::Def,
            ..Default::default()
        },
        children,
    }
}

// ---------------------------------------------------------------- items

#[derive(Debug, Clone, Copy, PartialEq)]
enum ItemKind {
    Folder,
    Comp,
    Footage,
}

/// A project item read from the file.
struct Item<'a> {
    kind: ItemKind,
    id: u32,
    name: String,
    label: i64,
    parent: Option<u32>,
    chunk: &'a Chunk<'a>,
    /// Prim path in the interchange document.
    path: String,
    /// Footage: what it is.
    footage: Option<Footage>,
    /// Comps: width, height (anchor point default of pre-comp layers).
    size: Option<(u32, u32)>,
}

#[derive(Debug, Clone)]
struct Footage {
    solid: Option<[f64; 4]>,
    /// AE File ▸ Import ▸ Placeholder: no file, drawn as colour bars.
    placeholder: bool,
    width: u32,
    height: u32,
    /// The pixels' width over their height (AE's Pixel Aspect Ratio).
    pixel_aspect: f64,
    file: Option<FootageFile>,
    /// Movies: length in seconds and frame rate.
    duration: Option<f64>,
    fps: Option<f64>,
    /// The file has a sound track (AE stores its sample rate).
    audio: bool,
    /// One layer of a PSD file: its index among the file's layer records
    /// (a group's two records count), its name, and whether it keeps the
    /// canvas's size (else its own, cropped).
    psd_layer: Option<(u32, String, bool)>,
    /// One layer of an Illustrator or PDF file.
    art_layer: Option<ArtLayer>,
    /// AE's record of a source BAE has none for ([`KEPT_SOURCE`]).
    kept: Option<Value>,
    /// Interpret Footage: the alpha where it is not what AE takes such a file
    /// for ([`alpha_mode`]), whether it is inverted, and the times it loops.
    alpha: Option<(&'static str, [f64; 3])>,
    inverted: bool,
    /// Interpret As Linear Light, where it is not "On for 32 bpc", as AE
    /// gives every item.
    linear_light: Option<&'static str>,
    /// Its color space, where OCIO manages the project's colors.
    ocio: Option<String>,
    loops: u32,
    /// The file's rate, where it is shown at another.
    file_fps: Option<f64>,
    /// Its fields and pulldown (`settings`).
    settings: Vec<(&'static str, Value)>,
}

/// `sspc` 73 (0 straight, 1 premultiplied, 2 ignored, 3 a file without
/// alpha) and 70 (the color it was multiplied with), when they are not as AE
/// has them for a file named `file` without looking at it.
fn alpha_mode(sspc: &Fields<'_>, file: &str) -> Option<(&'static str, [f64; 3])> {
    let mode = sspc.u8(73)?;
    let color = [70, 71, 72].map(|at| f64::from(sspc.u8(at).unwrap_or(0)) / 255.0);
    let usual = write::premultiplied(file);
    match mode {
        // (Said, for a file that may have none: it has alpha, and keeps it when it is
        // written again.)
        0 if usual || write::may_be_opaque(file) => Some(("straight", color)),
        1 if !usual || color != [0.0; 3] => Some(("premultiplied", color)),
        2 => Some(("ignore", color)),
        _ => None,
    }
}

/// The attribute that keeps AE's own record (`Pin `, deflated) of footage
/// from a source BAE cannot name: a sequence in alphabetical order (BAE shows
/// its first frame), a linked composition of another app.
const KEPT_SOURCE: &str = "ae:footage_source";

#[derive(Debug, Clone)]
struct FootageFile {
    path: String,
    /// The same from the project's folder, where AE looks when `path` is not
    /// there ([`beside_project`]).
    relative: Option<String>,
    sequence: Option<(u32, String)>,
    /// The sequence's last frame number.
    last: u32,
    /// Only a part of the sequence was imported (AE's `ImportOptions`).
    part: bool,
    /// A sequence in alphabetical order; `path` is its first frame.
    alphabetical: bool,
    /// The file as AE last read it: when it was modified (seconds since 1970)
    /// and its length. AE reads one that differs again. Of a Photoshop or a TIFF
    /// file AE has no length ([`unpacked_size`]).
    modified: Option<i64>,
    length: Option<i64>,
}

/// Whether `sspc` 204 is not the file's length but the size of the picture
/// unpacked, width × height × channels: one layer's own for each layer of a
/// Photoshop file (0 for an empty one). AE's importers of Photoshop and TIFF
/// files say that, all others the length (AE 26.2.1, tests/aep/formats, t29).
fn unpacked_size(kind: &[u8]) -> bool {
    matches!(kind, b"8BPS" | b"TIF ")
}

/// The seconds from AE's epoch (1904) to 1970.
const MAC_EPOCH: i64 = 2_082_844_800;

/// A footage file's path from the project's folder: as many folders up from
/// the project file as its alias says, then the last ones of its path (AE
/// 26.2.1 finds footage that moved along with the project so). 0: AE could
/// not find the file.
fn beside_project(alias: &serde_json::Value, path: &str) -> Option<String> {
    let count = |name| usize::try_from(alias.get(name)?.as_u64()?).ok();
    let up = count("ascendcount_base")?.checked_sub(1)?;
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let down = count("ascendcount_target").filter(|n| (1..=parts.len()).contains(n))?;
    let steps = std::iter::repeat_n("..", up).chain(parts[parts.len() - down..].iter().copied());
    Some(steps.collect::<Vec<_>>().join("/"))
}

fn footage_file(pin: &Chunk<'_>, sspc: &Fields<'_>) -> Option<FootageFile> {
    let alias_index = pin.children.iter().position(|c| c.is_list(b"Als2"))?;
    let alias = pin.children[alias_index].child(b"alas")?;
    let alias: serde_json::Value = bae_model::read_json(alias.data).ok()?;
    let path = alias.get("fullpath")?.as_str()?;
    let relative = beside_project(&alias, path);
    if alias.get("target_is_folder").and_then(|v| v.as_bool()) != Some(true) {
        let number = |high: Option<u32>, low: usize| {
            let v = (i64::from(high?) << 32) | i64::from(sspc.u32(low)?);
            (v > 0).then_some(v)
        };
        return Some(FootageFile {
            path: path.to_owned(),
            relative,
            sequence: None,
            last: 0,
            part: false,
            alphabetical: false,
            modified: number(sspc.u16(116).map(u32::from), 118).map(|t| t - MAC_EPOCH),
            length: number(sspc.u32(204), 208),
        });
    }

    // A numbered sequence stores a folder alias followed by the optional
    // prefix and suffix. Its first number and digit width are in sspc,
    // independent of the image format and of which frames are online.
    let first = sspc.u32(172)?;
    let digits = sspc.u32(180)? as usize;
    if !(1..=18).contains(&digits) {
        // In alphabetical order: the frames' names, listed.
        let names = pin.list_child(b"StVc")?.child(b"Utf8")?;
        let separator = if path.contains('\\') { '\\' } else { '/' };
        let folder = path.trim_end_matches(['/', '\\']);
        let name = std::str::from_utf8(names.data).ok()?;
        return Some(FootageFile {
            path: format!("{folder}{separator}{name}"),
            relative: relative.map(|folder| format!("{folder}/{name}")),
            sequence: None,
            last: 0,
            part: false,
            alphabetical: true,
            modified: None,
            length: None,
        });
    }
    let mut names = pin.children[alias_index + 1..]
        .iter()
        .take_while(|c| c.is(b"Utf8"))
        .map(|c| std::str::from_utf8(c.data).ok());
    let mut part = |flag| match sspc.u8(flag)? {
        0 => Some(""),
        1 => names.next().flatten(),
        _ => None,
    };
    let prefix = part(186)?;
    let suffix = part(187)?;
    let separator = if path.contains('\\') { '\\' } else { '/' };
    let folder = path.trim_end_matches(['/', '\\']);
    let name = format!("{prefix}{first:0digits$}{suffix}");
    Some(FootageFile {
        path: format!("{folder}{separator}{name}"),
        relative: relative.map(|folder| format!("{folder}/{name}")),
        sequence: Some((first, format!("{prefix}{}{suffix}", "#".repeat(digits)))),
        last: sspc.u32(176).unwrap_or(first).max(first),
        part: sspc.u8(185) == Some(1),
        alphabetical: false,
        modified: None,
        length: None,
    })
}

fn footage(item: &Chunk<'_>) -> Option<Footage> {
    let pin = item.list_child(b"Pin ")?;
    let sspc = Fields(pin.child(b"sspc")?.data);
    let kind = sspc.0.get(22..26)?;
    let width = sspc.u32(30)?;
    let height = sspc.u32(34)?;
    let pixel_aspect = match (sspc.u32(136), sspc.u32(140)) {
        (Some(n), Some(d)) if n > 0 && d > 0 => f64::from(n) / f64::from(d),
        _ => 1.0,
    };
    let opti = pin.child(b"opti").map(|c| Fields(c.data));
    if kind == b"Soli" {
        // ARGB floats after the "Soli" tag, then the solid's name.
        let o = opti?;
        let (a, r, g, b) = (o.f32(10)?, o.f32(14)?, o.f32(18)?, o.f32(22)?);
        return Some(Footage {
            solid: Some([f64::from(r), f64::from(g), f64::from(b), f64::from(a)]),
            placeholder: false,
            width,
            height,
            pixel_aspect,
            file: None,
            duration: None,
            fps: None,
            audio: false,
            psd_layer: None,
            art_layer: None,
            kept: None,
            alpha: None,
            inverted: false,
            linear_light: None,
            ocio: None,
            loops: 1,
            file_fps: None,
            settings: Vec::new(),
        });
    }
    let mut file = footage_file(pin, &sspc);
    if unpacked_size(kind)
        && let Some(file) = &mut file
    {
        file.length = None;
    }
    // A PSD's importer options name the layer (AE 26.2.1, tests/aep/t29):
    // its index at 14 (-1: the whole file, merged) and name at 344; the
    // canvas's size or the layer's at `sspc` 199. AE finds the layer by the
    // index.
    let psd_layer = opti
        .as_ref()
        .filter(|o| o.0.get(..4) == Some(b"8BPS"))
        .and_then(|o| {
            let index = u32::try_from(o.i32(14)?).ok()?;
            Some((index, o.cstr(344, 256), sspc.u8(199) == Some(1)))
        });
    // One layer of an Illustrator or PDF file (AE 26.2.1, tests/aep/art_layers): its
    // place at `sspc` 192 (-1: the whole file), its name at 68 of the importer's options,
    // how many the file has at 48. One of its own size (`sspc` 199) shows what is within
    // the sides at 16 (16.16), and of a file with more pages than one the second.
    let art_layer = opti
        .as_ref()
        .filter(|o| o.0.get(..4) == Some(b"TEXT"))
        .and_then(|o| {
            let own_size = sspc.u8(199) == Some(0);
            let side = |at| o.i32(at).map(|v| f64::from(v) / 65536.0);
            let area = || Some([side(16)?, side(20)?, side(24)?, side(28)?]);
            Some(ArtLayer {
                index: u32::try_from(sspc.i32(192)?).ok()?,
                name: o.cstr(68, 514),
                of: o.u32(48),
                area: own_size.then(area).flatten(),
                page: u32::from(own_size),
            })
        });
    // No source tag and no file: a placeholder (its name is in `opti`).
    let placeholder = kind.iter().all(|b| *b == 0) && file.is_none();
    let alphabetical = file.as_ref().is_some_and(|f| f.alphabetical);
    let kept = (alphabetical || file.is_none() && !placeholder)
        .then(|| pard::deflate(pin.data).map(|b| Value::Bytes(b.into())))
        .flatten();
    // Movies: frames / rate, and the rate as 16.16 (stills: 0).
    let duration = sspc.ratio(38, 42).filter(|d| *d > 0.0 && !alphabetical);
    let fps = sspc
        .u32(58)
        .map(|f| f64::from(f) / 65536.0)
        .filter(|f| *f > 0.0 && duration.is_some());
    let sequence = file.as_ref().is_some_and(|f| f.sequence.is_some());
    let shown = fps
        .filter(|_| !sequence && !placeholder)
        .and_then(|native| settings::assumed_rate(&sspc, native));
    let alpha = file.as_ref().and_then(|f| alpha_mode(&sspc, &f.path));
    Some(Footage {
        alpha,
        inverted: sspc.bit(69, 1),
        linear_light: match pin.list_child(b"CLRS").and_then(|c| c.child(b"linl")) {
            Some(l) if l.data.first() == Some(&0) => Some("off"),
            Some(l) if l.data.first() == Some(&1) => Some("on"),
            _ => None,
        },
        ocio: pin.list_child(b"CLRS").and_then(footage_colors::assigned),
        loops: sspc.u32(126).unwrap_or(1),
        solid: None,
        placeholder,
        width,
        height,
        pixel_aspect,
        settings: if placeholder {
            Vec::new()
        } else {
            settings::footage(&sspc)
        },
        file,
        duration,
        fps: shown.or(fps),
        file_fps: fps.filter(|_| shown.is_some()),
        audio: sspc.f64(160).is_some_and(|rate| rate > 0.0),
        psd_layer,
        art_layer,
        kept,
    })
}

/// AE's own record of footage `t`, a source BAE has none for
/// ([`KEPT_SOURCE`]); `None` when `t` is another file since.
fn kept_source(kept: &[u8], file: Option<&str>) -> Option<Vec<u8>> {
    let data = pard::inflate(kept)?;
    let pin = Chunk {
        id: *b"LIST",
        list: Some(*b"Pin "),
        data: &data,
        children: parse_chunks(&data, 0).ok()?,
    };
    let sspc = Fields(pin.child(b"sspc")?.data);
    let theirs = footage_file(&pin, &sspc).map(|f| f.path);
    let file_name = |path: &str| path.rsplit(['/', '\\']).next().map(str::to_owned);
    let same = theirs.as_deref().and_then(file_name) == file.and_then(file_name);
    same.then_some(data)
}

/// The name AE shows for an unnamed footage item: the solid's or the
/// placeholder's name, or the file name.
fn footage_name(item: &Chunk<'_>, f: &Footage) -> String {
    let opti = item
        .list_child(b"Pin ")
        .and_then(|p| p.child(b"opti"))
        .map(|c| Fields(c.data));
    if let Some(o) = opti {
        if f.solid.is_some() {
            return o.cstr(26, 256);
        }
        if f.placeholder {
            return o.cstr(10, 256);
        }
    }
    if let Some(FootageFile {
        sequence: Some((first, pattern)),
        last,
        part,
        ..
    }) = &f.file
    {
        let range = (i64::from(*first), i64::from(*last));
        return bae_model::asset::sequence_name(pattern, range, *part);
    }
    // A project saved on Windows has `\` paths (`\\server\share\…` too).
    let file = f
        .file
        .as_ref()
        .and_then(|f| f.path.rsplit(['/', '\\']).next())
        .filter(|n| !n.is_empty())
        .unwrap_or("Footage");
    // One layer of a file: "layer/file.psd", as AE names it.
    let of_psd = f.psd_layer.as_ref().map(|(_, layer, _)| layer);
    match of_psd.or(f.art_layer.as_ref().map(|l| &l.name)) {
        Some(layer) if !layer.is_empty() => format!("{layer}/{file}"),
        _ => file.to_owned(),
    }
}

/// The comment of an item or a layer, as AE's scripts name it.
const COMMENT: &str = "ae:comment";

/// The comment (`cmta`) of an item or a layer.
fn comment(of: &Chunk<'_>) -> Option<String> {
    let data = of.child(b"cmta")?.data;
    let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
    let text = String::from_utf8_lossy(&data[..end]).into_owned();
    Some(text).filter(|t| !t.is_empty())
}

fn collect_items<'a>(chunks: &'a [Chunk<'a>], parent: Option<u32>, out: &mut Vec<Item<'a>>) {
    for c in chunks.iter().filter(|c| c.is_list(b"Item")) {
        let Some(idta) = c.child(b"idta").map(|i| Fields(i.data)) else {
            continue;
        };
        let (Some(ty), Some(id)) = (idta.u16(0), idta.u32(16)) else {
            continue;
        };
        let kind = match ty {
            1 => ItemKind::Folder,
            4 => ItemKind::Comp,
            7 => ItemKind::Footage,
            _ => continue,
        };
        let label = i64::from(idta.u8(58).unwrap_or(0));
        let footage = (kind == ItemKind::Footage).then(|| footage(c)).flatten();
        let mut name = c.utf8().unwrap_or_default();
        if name.is_empty() {
            name = match &footage {
                Some(f) => footage_name(c, f),
                None => "Item".into(),
            };
        }
        let size = (kind == ItemKind::Comp)
            .then(|| {
                let cd = Fields(c.child(b"cdta")?.data);
                Some((u32::from(cd.u16(140)?), u32::from(cd.u16(142)?)))
            })
            .flatten();
        out.push(Item {
            kind,
            id,
            name,
            label,
            parent,
            chunk: c,
            path: String::new(),
            footage,
            size,
        });
        if kind == ItemKind::Folder
            && let Some(sub) = c.list_child(b"Sfdr")
        {
            collect_items(&sub.children, Some(id), out);
        }
    }
}

// ---------------------------------------------------------------- reader

struct Reader<'a> {
    items: Vec<Item<'a>>,
    by_id: HashMap<u32, usize>,
    report: Vec<ReportItem>,
    /// Effect parameter types by matchName (AE writes an effect's
    /// definitions once per project, not with every instance).
    param_types: HashMap<String, u8>,
    /// Each comp's Essential Graphics controllers (by comp item id), read
    /// first: pre-comp layers name their values after them.
    controllers: HashMap<u32, Vec<Controller>>,
    /// The pseudo effects' definitions (by matchName), kept with their
    /// instances.
    pseudo: HashMap<String, bae_model::EffectDef>,
    /// What the parameters AE left out are, by effect ([`pard::unset`]).
    unset: HashMap<String, Vec<(String, pard::Unset)>>,
}

/// Every effect parameter definition (`parT`: `tdmn` + `pard`) in the file.
fn param_types(chunks: &[Chunk<'_>], out: &mut HashMap<String, u8>) {
    for c in chunks {
        if c.is_list(b"parT") {
            let mut mn = None;
            for d in &c.children {
                if d.is(b"tdmn") {
                    mn = Some(Fields(d.data).cstr(0, d.data.len()));
                } else if d.is(b"pard")
                    && let (Some(mn), Some(t)) = (mn.take(), Fields(d.data).u8(15))
                {
                    out.entry(mn).or_insert(t);
                }
            }
        } else if !c.children.is_empty() {
            param_types(&c.children, out);
        }
    }
}

/// Project Settings: color depth (`nnhd`), the working space (the profile
/// AE names in the JSON after `PwCs`; `{}` = None), Linearize Working Space
/// (`lnrp`) and Blend Colors Using 1.0 Gamma (`lnrb`).
fn project_settings(root: &[Chunk<'_>]) -> PrimSpec {
    let mut spec = PrimSpec::def(PrimType::PROJECT);
    if let Some(depth) = root
        .iter()
        .find(|c| c.is(b"nnhd"))
        .and_then(|c| c.data.get(24))
        .and_then(|&i| ["8", "16", "32"].get(usize::from(i)))
    {
        set(&mut spec, "bit_depth", Value::Enum((*depth).to_owned()));
    }
    // Frames, else timecode (`nnhd` byte 8).
    if root
        .iter()
        .any(|c| c.is(b"nnhd") && c.data.get(8) == Some(&1))
    {
        set(&mut spec, "time_display", Value::Enum("frames".into()));
    }
    if let Some(name) = color::working_space(root) {
        set(&mut spec, "working_space", Value::String(name));
    }
    for (id, attr) in [
        (b"lnrp", "linearize"),
        (b"lnrb", "blend_colors_using_gamma_1"),
    ] {
        if root.iter().any(|c| c.is(id) && c.data.first() == Some(&1)) {
            set(&mut spec, attr, Value::Bool(true));
        }
    }
    set(
        &mut spec,
        "expression_engine",
        Value::Enum(legacy::expression_engine(root).into()),
    );
    spec
}

/// The generator of a document read from an `.aep` here.
pub(crate) const GENERATOR: &str = "bae-aep-reader";

/// Whether `attr` of `/project` keeps something of AE's for its next `.aep`:
/// an effect's definition, the working space's profile.
pub(crate) fn is_kept(attr: &str) -> bool {
    pard::is_kept(attr) || color::is_kept(attr)
}

/// Whether `attr` of `/project` is a setting of AE's that BAE only keeps: a
/// project opened has it, one that is imported into another does not.
pub(crate) fn is_kept_setting(attr: &str) -> bool {
    settings::is_kept(attr)
}

/// The definitions of every effect an AE project uses, as AE wrote them into
/// it (`EfdG`): what AE's own effects are, for tests and tools without the
/// app's registry (`encode` takes such a lookup).
pub fn effect_definitions(bytes: &[u8]) -> Result<HashMap<String, bae_model::EffectDef>, Error> {
    if !is_aep(bytes) {
        return Err(format_error(
            "not an After Effects project (no RIFX/Egg! header)",
        ));
    }
    let len = u32::from_be_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    let body = bytes
        .get(12..(8 + len).min(bytes.len()))
        .ok_or_else(|| format_error("truncated"))?;
    Ok(pard::all_definitions(&parse_chunks(body, 0)?))
}

pub fn read_aep(bytes: &[u8], file_name: &str) -> Result<Interchange, Error> {
    let mut doc = read_as_named(bytes, file_name)?;
    path_names::restore(&mut doc, bytes);
    Ok(doc)
}

/// The project in `bytes` with its paths made from the names in it only.
fn read_as_named(bytes: &[u8], file_name: &str) -> Result<Interchange, Error> {
    if !is_aep(bytes) {
        return Err(format_error(
            "not an After Effects project (no RIFX/Egg! header)",
        ));
    }
    let len = u32::from_be_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    let body = bytes
        .get(12..(8 + len).min(bytes.len()))
        .ok_or_else(|| format_error("truncated"))?;
    let root = parse_chunks(body, 0)?;
    let fold = root
        .iter()
        .find(|c| c.is_list(b"Fold"))
        .ok_or_else(|| format_error("no project folder (Fold)"))?;
    let mut items = Vec::new();
    collect_items(&fold.children, None, &mut items);
    let by_id = items.iter().enumerate().map(|(i, it)| (it.id, i)).collect();
    let mut types = HashMap::new();
    param_types(&root, &mut types);
    let mut unset = HashMap::new();
    pard::unset(&root, &mut unset);
    let controllers = items
        .iter()
        .filter(|it| it.kind == ItemKind::Comp)
        .map(|it| (it.id, controllers(it.chunk)))
        .collect();
    let mut reader = Reader {
        items,
        by_id,
        report: Vec::new(),
        param_types: types,
        controllers,
        pseudo: pard::project_definitions(&root),
        unset,
    };
    reader.assign_paths();

    let mut doc = Interchange::new(Generator {
        name: GENERATOR.into(),
        version: crate::format::FORMAT_VERSION.into(),
    });
    doc.source = Some(Source {
        project_path: None,
        project_name: Some(file_name.to_owned()),
    });
    let mut spec = project_settings(&root);
    for (name, kept) in pard::plug_ins(&root)
        .into_iter()
        .chain(color::profile(&root))
    {
        set(&mut spec, &name, kept);
    }
    for (name, setting) in settings::project(&root) {
        set(&mut spec, name, setting);
    }
    if !spec.attrs.is_empty() {
        doc.prims.push(PrimTree {
            name: "project".into(),
            spec,
            children: Vec::new(),
        });
    }
    let folders = reader.folders();
    let mut assets = reader.assets();
    let config = color::configuration(doc.root("project")).flatten();
    assets
        .iter_mut()
        .for_each(|a| color::automatic(a, config.as_deref()));
    let comps = reader.comps();
    say_what_was_longer(&mut assets, &comps);
    for (name, list) in [("folders", folders), ("assets", assets), ("comps", comps)] {
        if !list.is_empty() {
            doc.prims.push(container(name, list));
        }
    }
    doc.report.unsupported = reader.report;
    Ok(doc)
}

/// Footage that plays once and has layers going on past its end was longer (it
/// looped, or was another file), and AE shows nothing there. Its loop count
/// says so ([`bae_model::asset::interpreted_end`]).
fn say_what_was_longer(assets: &mut [PrimTree], comps: &[PrimTree]) {
    let value = |t: &PrimTree, name: &str| t.spec.attrs.get(name).and_then(|a| a.value.clone());
    let time = |t: &PrimTree, name: &str| value(t, name).and_then(|v| v.as_time());
    let mut ends = HashMap::<String, f64>::new();
    let layers = comps.iter().flat_map(|comp| &comp.children);
    for layer in layers.flat_map(|folder| &folder.children) {
        let remapped = value(layer, "time_remap_enabled") == Some(Value::Bool(true));
        if let Some(Value::PrimRef(source)) = value(layer, "source")
            && let Some((start, out)) = time(layer, "start_time").zip(time(layer, "out_point"))
            && let Some(Value::Float(stretch)) = value(layer, "stretch")
            && !remapped
            && stretch > 0.0
        {
            let end = (out - start).as_seconds() * 100.0 / stretch;
            let last = ends.entry(source.name().to_owned()).or_default();
            *last = last.max(end);
        }
    }
    for asset in assets {
        // (Out points are on frames of the comp.)
        let is_past = ends.get(&asset.name).is_some_and(|end| {
            time(asset, "duration").is_some_and(|length| *end > length.as_seconds() + 0.05)
        });
        if is_past && value(asset, bae_model::asset::LOOP).is_none() {
            set(&mut asset.spec, bae_model::asset::LOOP, Value::Int(1));
        }
    }
}

impl<'a> Reader<'a> {
    /// Unique prim names per container, like the export script's.
    fn assign_paths(&mut self) {
        let mut taken: HashMap<&'static str, Vec<String>> = HashMap::new();
        for it in &mut self.items {
            let (container, fallback) = match it.kind {
                ItemKind::Folder => ("folders", "folder"),
                ItemKind::Comp => ("comps", "comp"),
                ItemKind::Footage => ("assets", "asset"),
            };
            let names = taken.entry(container).or_default();
            let name = unique_name(&sanitize(&it.name, fallback), |n| {
                names.iter().any(|t| t == n)
            });
            names.push(name.clone());
            it.path = format!("/{container}/{name}");
        }
    }

    fn item(&self, id: u32) -> Option<&Item<'a>> {
        self.by_id.get(&id).map(|i| &self.items[*i])
    }

    fn base(&self, it: &Item<'_>, ty: PrimType) -> PrimTree {
        let mut spec = PrimSpec::def(ty);
        set(&mut spec, bae_model::AE_ID, Value::Int(i64::from(it.id)));
        set(&mut spec, "name", Value::String(it.name.clone()));
        set(&mut spec, "label", Value::Int(it.label));
        if let Some(comment) = comment(it.chunk) {
            set(&mut spec, COMMENT, Value::String(comment));
        }
        if let Some(p) = it.parent.and_then(|p| self.item(p))
            && let Ok(path) = bae_model::PrimPath::new(&p.path)
        {
            set(&mut spec, "ae:parentFolder", Value::PrimRef(path));
        }
        PrimTree {
            name: it.path.rsplit('/').next().unwrap_or_default().to_owned(),
            spec,
            children: Vec::new(),
        }
    }

    fn folders(&self) -> Vec<PrimTree> {
        self.items
            .iter()
            .filter(|it| it.kind == ItemKind::Folder)
            .map(|it| self.base(it, PrimType::FOLDER))
            .collect()
    }

    fn assets(&mut self) -> Vec<PrimTree> {
        let mut out = Vec::new();
        for i in 0..self.items.len() {
            let it = &self.items[i];
            if it.kind != ItemKind::Footage {
                continue;
            }
            let mut t = self.base(it, PrimType::ASSET);
            match &it.footage {
                Some(f) => {
                    set(&mut t.spec, "width", Value::Int(i64::from(f.width)));
                    set(&mut t.spec, "height", Value::Int(i64::from(f.height)));
                    set(&mut t.spec, "pixel_aspect", Value::Float(f.pixel_aspect));
                    if let Some(guides) = settings::guides(it.chunk, (f.width, f.height)) {
                        set(&mut t.spec, "guides", guides);
                    }
                    if let Some(c) = f.solid {
                        set(&mut t.spec, "kind", Value::Enum("solid".into()));
                        set(&mut t.spec, "solid_color", Value::Color(c));
                    } else {
                        let sequence = f.file.as_ref().and_then(|f| f.sequence.as_ref());
                        let kind = if sequence.is_some() {
                            "sequence"
                        } else if f.placeholder {
                            "placeholder"
                        } else {
                            "footage"
                        };
                        set(&mut t.spec, "kind", Value::Enum(kind.into()));
                        if !f.placeholder {
                            let video = f.width > 0 && f.height > 0;
                            set(&mut t.spec, "has_video", Value::Bool(video));
                            set(&mut t.spec, "has_audio", Value::Bool(f.audio));
                        }
                        if let Some(file) = &f.file {
                            set(
                                &mut t.spec,
                                "file:original",
                                Value::String(file.path.clone()),
                            );
                            if let Some(relative) = &file.relative {
                                let relative = Value::String(relative.clone());
                                set(&mut t.spec, "file:relative", relative);
                            }
                            if let Some(length) = file.length {
                                set(&mut t.spec, "file:size", Value::Int(length));
                            }
                            if let Some(time) = file.modified {
                                set(&mut t.spec, "file:mtime", Value::Int(time * 1000));
                            }
                        }
                        // BAE's key of a layer by its index (`bae_model::psd`).
                        if let Some((index, name, canvas)) = &f.psd_layer {
                            let key = bae_model::psd::LayerImage {
                                key: bae_model::psd::LayerKey::Index(*index),
                                canvas: *canvas,
                                mask: Default::default(),
                            };
                            for (k, v) in key.attributes() {
                                set(&mut t.spec, k, v);
                            }
                            if !name.is_empty() {
                                set(&mut t.spec, "psd:layer_name", Value::String(name.clone()));
                            }
                        }
                        for (k, v) in f.art_layer.iter().flat_map(ArtLayer::attributes) {
                            set(&mut t.spec, k, v);
                        }
                        if let Some((first, pattern)) = sequence {
                            set(
                                &mut t.spec,
                                "sequence:first_frame",
                                Value::Int(i64::from(*first)),
                            );
                            set(
                                &mut t.spec,
                                "sequence:pattern",
                                Value::String(pattern.clone()),
                            );
                            if f.file.as_ref().is_some_and(|f| f.part) {
                                set(&mut t.spec, "sequence:part", Value::Bool(true));
                            }
                        }
                        if let Some(kept) = &f.kept {
                            set(&mut t.spec, KEPT_SOURCE, kept.clone());
                        }
                        if let Some((mode, [r, g, b])) = f.alpha {
                            set(&mut t.spec, "alpha_mode", Value::Enum(mode.into()));
                            if mode == "premultiplied" {
                                let color = Value::Color([r, g, b, 1.0]);
                                set(&mut t.spec, "premultiply_color", color);
                            }
                        }
                        if f.inverted {
                            set(&mut t.spec, "ae:invertAlpha", Value::Bool(true));
                        }
                        if let Some(mode) = f.linear_light {
                            set(&mut t.spec, "linear_light", Value::Enum(mode.into()));
                        }
                        if let Some(space) = &f.ocio {
                            set(&mut t.spec, "color_space", Value::String(space.clone()));
                        }
                        if f.loops > 1 {
                            set(&mut t.spec, "loop", Value::Int(i64::from(f.loops)));
                        }
                        if let Some(d) = f.duration {
                            set(&mut t.spec, "duration", time(d));
                        }
                        if let Some(fps) = f.fps {
                            set(
                                &mut t.spec,
                                "frame_rate",
                                Value::FrameRate(FrameRate::from_fps(fps)),
                            );
                        }
                        if let Some(fps) = f.file_fps {
                            let rate = Value::FrameRate(FrameRate::from_fps(fps));
                            set(&mut t.spec, settings::FILE_RATE, rate);
                        }
                        for (name, setting) in &f.settings {
                            set(&mut t.spec, name, setting.clone());
                        }
                    }
                }
                None => {
                    let path = it.path.clone();
                    self.unsupported(&path, None, "footage whose source could not be read");
                }
            }
            out.push(t);
        }
        out
    }

    fn unsupported(&mut self, path: &str, what: Option<&str>, message: &str) {
        unsupported(&mut self.report, path, what, message);
    }

    fn comps(&mut self) -> Vec<PrimTree> {
        let mut out = Vec::new();
        for i in 0..self.items.len() {
            if self.items[i].kind == ItemKind::Comp {
                out.push(self.comp(i));
            }
        }
        // A comp publishes properties of other comps too.
        let comps = self.items.iter().filter(|it| it.kind == ItemKind::Comp);
        let by_id: HashMap<u32, &PrimTree> = comps.map(|it| it.id).zip(&out).collect();
        let mut report = Vec::new();
        let comps = self.items.iter().filter(|it| it.kind == ItemKind::Comp);
        let lists: Vec<_> = comps
            .map(|it| self.essential(it, &by_id, &mut report))
            .collect();
        for (t, list) in out.iter_mut().zip(lists) {
            let before = t.children.iter().position(|c| c.name == "layers");
            let at = before.unwrap_or(t.children.len());
            t.children.splice(at..at, list);
        }
        self.report.extend(report);
        self.values_of_unread(&out);
        keep_unread(&mut out, &self.report);
        out
    }

    /// Reports the values layers of `comps` give properties that were not found
    /// ([`Reader::essential`]): they are not read either.
    fn values_of_unread(&mut self, comps: &[PrimTree]) {
        let listed = |t: &PrimTree, entry: &str| {
            fn within(t: &PrimTree, entry: &str) -> bool {
                t.name == entry || t.children.iter().any(|c| within(c, entry))
            }
            (t.children.iter()).any(|c| c.name == "essential" && within(c, entry))
        };
        let by_path: HashMap<String, &PrimTree> = comps
            .iter()
            .map(|t| (format!("/comps/{}", t.name), t))
            .collect();
        for t in comps {
            let layers = t.children.iter().filter(|c| c.name == "layers");
            for layer in layers.flat_map(|l| &l.children) {
                let source = layer.spec.attrs.get("source");
                let Some(Value::PrimRef(source)) = source.and_then(|a| a.value.as_ref()) else {
                    continue;
                };
                let Some(shown) = by_path.get(source.as_str()) else {
                    continue;
                };
                let it = self.items.iter().find(|it| it.path == source.as_str());
                let controllers = it.and_then(|it| self.controllers.get(&it.id));
                for c in controllers.into_iter().flatten() {
                    let attr = format!("{}{}", bae_model::essential::OVERRIDE_PREFIX, c.entry);
                    if layer.spec.attrs.contains_key(&attr) && !listed(shown, &c.entry) {
                        let path = format!("/comps/{}/layers/{}", t.name, layer.name);
                        unsupported(&mut self.report, &path, Some(&c.name), NOT_READ_YET);
                    }
                }
            }
        }
    }

    /// The comp's Essential Graphics: the published properties, as prims of the
    /// interchange, where they are in the comps `read`.
    fn essential(
        &self,
        it: &Item<'_>,
        read: &HashMap<u32, &PrimTree>,
        report: &mut Vec<ReportItem>,
    ) -> Option<PrimTree> {
        let listed = essential_entries(it.chunk);
        if listed.is_empty() {
            return None;
        }
        let controllers = self.controllers.get(&it.id);
        let mut property = |i: usize| {
            let c = controllers?.get(i)?;
            let comps = [c.comp, Some(it.id)].into_iter().flatten();
            let found = comps
                .filter_map(|id| read.get(&id))
                .find_map(|t| c.resolve(t));
            let Some((target, attr)) = found else {
                unsupported(report, &it.path, Some(&c.name), NOT_READ_YET);
                return None;
            };
            let mut spec = PrimSpec::def(PrimType::ESSENTIAL_PROPERTY);
            set(&mut spec, "name", Value::String(c.name.clone()));
            if let Ok(target) = bae_model::PrimPath::new(&target) {
                set(&mut spec, "target", Value::PrimRef(target));
            }
            set(&mut spec, "target_attr", Value::String(attr));
            Some(PrimTree {
                name: c.entry.clone(),
                spec,
                children: Vec::new(),
            })
        };
        let entries = essential_tree(&listed, &mut property);
        Some(container("essential", entries))
    }

    fn comp(&mut self, index: usize) -> PrimTree {
        let it = &self.items[index];
        let chunk = it.chunk;
        let path = it.path.clone();
        let mut t = self.base(it, PrimType::COMP);
        let cd = Fields(chunk.child(b"cdta").map_or(&[][..], |c| c.data));
        // Time base: ticks per second, and one frame in ticks.
        let frame = cd.u32(4).filter(|f| *f > 0).unwrap_or(1);
        let base = cd.u32(8).filter(|b| *b > 0).unwrap_or(30);
        let clock = Clock {
            base: f64::from(base),
            fps: f64::from(base) / f64::from(frame),
        };
        let rate = reduce(base, frame);
        let ticks = |at: usize| cd.ratio(at, at + 4);
        let s = &mut t.spec;
        if let Some((w, h)) = it.size {
            set(s, "width", Value::Int(i64::from(w)));
            set(s, "height", Value::Int(i64::from(h)));
        }
        let pixel_aspect = match (cd.u32(144), cd.u32(148)) {
            (Some(n), Some(d)) if d > 0 => f64::from(n) / f64::from(d),
            _ => 1.0,
        };
        set(s, "pixel_aspect", Value::Float(pixel_aspect));
        set(s, "frame_rate", Value::FrameRate(rate));
        let duration = ticks(44).unwrap_or(0.0);
        set(s, "duration", time(duration));
        // Where the time indicator is.
        if let Some(now) = ticks(20).filter(|t| *t != 0.0) {
            set(s, "ae:time", time(now));
        }
        if let Some(guides) = settings::guides(chunk, it.size.unwrap_or((0, 0))) {
            set(s, "guides", guides);
        }
        let start = ticks(28).unwrap_or(0.0);
        set(s, "work_area_start", time(start));
        let end = if cd.i32(36) == Some(-1) {
            duration
        } else {
            ticks(36).unwrap_or(duration)
        };
        set(s, "work_area_duration", time((end - start).max(0.0)));
        if let (Some(r), Some(g), Some(b)) = (cd.u8(52), cd.u8(53), cd.u8(54)) {
            let c = |v: u8| f64::from(v) / 255.0;
            set(s, "bg_color", Value::Color([c(r), c(g), c(b), 1.0]));
        }
        set(s, "motion_blur", Value::Bool(cd.bit(139, 3)));
        set(s, "ae:frameBlending", Value::Bool(cd.bit(139, 4)));
        set(s, "preserve_frame_rate", Value::Bool(cd.bit(139, 5)));
        set(s, "preserve_resolution", Value::Bool(cd.bit(139, 7)));
        set(s, "ae:hideShyLayers", Value::Bool(cd.bit(139, 0)));
        // Resolution (steps across and down), start timecode (seconds),
        // drop-frame timecode (`cdrp`).
        if let (Some(x), Some(y)) = (cd.u16(0), cd.u16(2))
            && x > 0
            && y > 0
        {
            set(
                s,
                "ae:resolutionFactor",
                Value::Vec2([f64::from(x), f64::from(y)]),
            );
        }
        if let Some(start) = cd.ratio(164, 168) {
            set(s, "display_start_time", time(start));
        }
        let drop_frame = chunk
            .child(b"cdrp")
            .is_some_and(|c| c.data.first() == Some(&1));
        set(s, "ae:dropFrame", Value::Bool(drop_frame));
        if let Some(a) = cd.u32(172) {
            set(s, "shutter_angle", Value::Float(f64::from(a)));
        }
        if let Some(phase) = cd.i32(180) {
            set(s, "shutter_phase", Value::Float(f64::from(phase)));
        }
        if let Some(n) = cd.u32(200) {
            set(s, "motion_blur_samples", Value::Int(i64::from(n)));
        }
        if let Some(n) = cd.u32(196) {
            set(
                s,
                "ae:motionBlurAdaptiveSampleLimit",
                Value::Int(i64::from(n)),
            );
        }
        // The 3D renderer: a `PRin` list with its match name (none: Classic
        // 3D, whose match name is "ADBE Advanced 3d").
        let renderer = chunk
            .list_child(b"PRin")
            .and_then(|l| l.child(b"prin"))
            .map(|p| Fields(p.data).cstr(4, 48));
        match renderer.as_deref() {
            Some("ADBE Calder") => set(s, "renderer", Value::Enum("advanced_3d".into())),
            Some("ADBE Ernst") => set(s, "renderer", Value::Enum("cinema_4d".into())),
            _ => {}
        }
        let comp = CompFrame {
            size: it.size.unwrap_or((0, 0)),
            pixel_aspect,
        };

        self.default_camera(chunk, &path, clock, comp, s);

        // Layers, topmost first; ids to prim names for parents and mattes.
        let lists: Vec<&Chunk<'_>> = chunk
            .children
            .iter()
            .filter(|c| c.is_list(b"Layr"))
            .collect();
        let mut names: Vec<String> = Vec::new();
        let mut ids: HashMap<u32, String> = HashMap::new();
        let mut infos: Vec<LayerInfo> = lists
            .iter()
            .map(|l| {
                let info = LayerInfo::read(l, self);
                let name = unique_name(&sanitize(&info.name, "layer"), |n| {
                    names.iter().any(|t| t == n)
                });
                names.push(name.clone());
                ids.insert(info.id, name);
                info
            })
            .collect();
        legacy::track_mattes(&mut infos);
        let mut layers = Vec::new();
        let mut report = std::mem::take(&mut self.report);
        for (info, (list, name)) in infos.iter().zip(lists.iter().zip(&names)) {
            let layer_path = format!("{path}/layers/{name}");
            layers.push(self.layer(
                info,
                list,
                name,
                &layer_path,
                &path,
                &ids,
                clock,
                comp,
                &mut report,
            ));
        }
        trackers::targets(&mut layers);
        // Comp markers: on the comp's marker layer (`SecL`).
        if let Some(secl) = chunk.children.iter().find(|c| c.is_list(b"SecL")) {
            let info = LayerInfo::read(secl, self);
            if let Some(mrst) = secl
                .list_child(b"tdgp")
                .and_then(|root| root.group_item("ADBE Marker"))
            {
                let markers = read_markers(mrst, &clock, &info, &path, &mut report);
                if !markers.is_empty() {
                    t.children.push(container("markers", markers));
                }
            }
        }
        let listed = !essential_entries(chunk).is_empty();
        // What AE names it at first ("Untitled") is no name.
        let name = template_name(chunk)
            .filter(|n| listed || !["", "Untitled", "未命名"].contains(&n.as_str()));
        if let Some(name) = name {
            set(&mut t.spec, "essential_name", Value::String(name));
        }
        self.report = report;
        if !layers.is_empty() {
            t.children.push(container("layers", layers));
        }
        t
    }

    #[allow(clippy::too_many_arguments)]
    fn layer(
        &self,
        info: &LayerInfo,
        list: &Chunk<'_>,
        name: &str,
        layer_path: &str,
        comp_path: &str,
        ids: &HashMap<u32, String>,
        clock: Clock,
        comp: CompFrame,
        report: &mut Vec<ReportItem>,
    ) -> PrimTree {
        let comp_size = comp.size;
        let mut spec = PrimSpec::def(PrimType::LAYER);
        let s = &mut spec;
        set(s, "name", Value::String(info.name.clone()));
        set(s, "kind", Value::Enum(info.kind.into()));
        set(s, "label", Value::Int(i64::from(info.label)));
        if let Some(comment) = comment(list) {
            set(s, COMMENT, Value::String(comment));
        }
        // AE's own id, so plug-ins' and scripts' references to it hold.
        set(s, bae_model::AE_ID, Value::Int(i64::from(info.id)));
        let source = info.source.and_then(|id| self.item(id));
        if let Some(src) = source
            && let Ok(p) = bae_model::PrimPath::new(&src.path)
        {
            set(s, "source", Value::PrimRef(p));
        }
        let layer_ref = |id: u32| {
            ids.get(&id)
                .and_then(|n| bae_model::PrimPath::new(&format!("{comp_path}/layers/{n}")).ok())
        };
        if let Some(p) = info.parent.and_then(layer_ref) {
            set(s, "parent", Value::PrimRef(p));
        }
        if let Some(p) = info.matte_layer.and_then(layer_ref) {
            set(s, "track_matte_layer", Value::PrimRef(p));
        }
        let to_comp = |t: f64| clock.snap(info.start + t * info.stretch / 100.0);
        set(s, "start_time", time(info.start));
        // In and out points are layer times; AE reports them in comp time
        // (on a reversed layer the in point is the later one).
        set(s, "in_point", time(to_comp(info.in_point)));
        set(s, "out_point", time(to_comp(info.out_point)));
        set(s, "stretch", Value::Float(info.stretch));
        let av = !matches!(info.kind, "camera" | "light");
        // Time Remapping is kept (hidden) on every layer; shown when it is on.
        let remap_on = list
            .list_child(b"tdgp")
            .and_then(|root| root.group_item("ADBE Time Remapping"))
            .and_then(|c| c.child(b"tdsb"))
            .and_then(|sb| Fields(sb.data).u32(0))
            .is_some_and(|f| f & 2 == 0);
        for (attr, on) in [
            ("enabled", info.flags.enabled),
            ("audio_enabled", info.flags.audio),
            ("solo", info.flags.solo),
            ("shy", info.flags.shy),
            ("locked", info.flags.locked),
            ("guide", info.flags.guide),
            ("three_d", info.flags.three_d),
            ("adjustment_layer", info.flags.adjustment),
            ("collapse_transformation", info.flags.collapse),
            ("motion_blur", info.flags.motion_blur),
            ("time_remap_enabled", remap_on),
            ("ae:effectsActive", info.flags.effects),
            ("ae:preserveTransparency", info.flags.preserve),
        ] {
            // Cameras and lights have only the video, solo, shy and lock switches,
            // and a light may be one of the layers below it alone.
            if av
                || matches!(attr, "enabled" | "solo" | "shy" | "locked")
                || (attr == "adjustment_layer" && on && info.kind == "light")
            {
                set(s, attr, Value::Bool(on));
            }
        }
        if info.flags.per_char_3d {
            set(s, "text:per_char_3d", Value::Bool(true));
        }
        if av {
            let sampling = if info.flags.bicubic {
                "bicubic"
            } else {
                "bilinear"
            };
            set(s, "sampling", Value::Enum(sampling.into()));
            let blending = match (info.flags.frame_blend, info.flags.pixel_motion) {
                (false, _) => "no_frame_blend",
                (true, false) => "frame_mix",
                (true, true) => "pixel_motion",
            };
            set(s, "ae:frameBlendingType", Value::Enum(blending.into()));
        }
        if let Some(t) = BLEND_MODES
            .iter()
            .find(|(v, _)| *v == info.blend)
            .map(|(_, t)| *t)
        {
            let token = if t == "dissolve" && info.dancing {
                "dancing_dissolve"
            } else {
                t
            };
            set(s, "blend_mode", Value::Enum(token.into()));
        } else if info.kind != "camera" && info.kind != "light" {
            unsupported(
                report,
                layer_path,
                Some(&format!("blend mode {}", info.blend)),
                "a blend mode BAE does not know",
            );
        }
        let orient = if info.flags.along_path {
            "along_path"
        } else if info.flags.towards {
            // Towards the camera; a camera or light: its point of interest.
            "towards_point_of_interest"
        } else {
            "off"
        };
        set(s, "auto_orient", Value::Enum(orient.into()));
        if info.towards_letters {
            set(s, "ae:autoOrient", Value::Enum(LETTERS_ORIENT.into()));
            unsupported(report, layer_path, Some("Auto-Orient"), LETTERS_KEPT);
        }
        if info.kind == "light"
            && let Some(t) = LIGHT_TYPES.get(usize::from(info.light))
        {
            set(s, "light:type", Value::Enum((*t).into()));
            // An environment light's picture.
            if let Some(picture) = info.source.and_then(layer_ref) {
                set(s, "light:source", Value::PrimRef(picture));
            }
        }
        if info.flags.environment {
            set(s, "environment_layer", Value::Bool(true));
        }
        if info.named {
            set(s, "ae:isNameSet", Value::Bool(true));
        }
        let size =
            source.and_then(|s| Some((s.footage.as_ref()?.width, s.footage.as_ref()?.height)));
        let size = source.and_then(|s| s.size).or(size).unwrap_or(comp_size);
        if let Some(guides) = settings::guides(list, size) {
            set(s, "ae:guides", guides);
        }
        // Which animation of its file a 3D model plays, by its number.
        let animation = list.child(b"mdla").and_then(|c| c.data.first_chunk::<4>());
        if let Some(number) = animation.map(|b| u32::from_le_bytes(*b)).filter(|n| *n > 0) {
            set(s, "model:clip", Value::String(format!("#{number}")));
        }
        let shape = (info.kind == "mesh").then(|| usize::from(info.light));
        if let Some(shape) = shape.and_then(|s| mesh::SHAPES.get(s)) {
            set(s, "mesh:shape", Value::Enum((*shape).into()));
        }
        if av {
            if let Some(t) = TRACK_MATTES.get(usize::from(info.matte)) {
                set(s, "track_matte", Value::Enum((*t).into()));
            }
            if let Some(q) = QUALITIES.get(usize::from(info.quality)) {
                set(s, "quality", Value::Enum((*q).into()));
            }
        }

        // Properties.
        let mut props = list
            .list_child(b"tdgp")
            .map(transform_props)
            .unwrap_or_default();
        let cx = PropContext {
            clock: &clock,
            layer: info,
            path: layer_path,
        };
        let mut markers = Vec::new();
        for (mn, c) in list.list_child(b"tdgp").map(items).unwrap_or_default() {
            match mn.as_str() {
                // Read below.
                "ADBE Transform Group"
                | "ADBE Effect Parade"
                | "ADBE Mask Parade"
                | "ADBE Root Vectors Group"
                | "ADBE Text Properties"
                | "ADBE MTrackers"
                // Essential Properties (`Reader::overrides`).
                | "ADBE Layer Overrides" => {}
                "ADBE Marker" if c.is_list(b"mrst") => {
                    markers = read_markers(c, &clock, info, layer_path, report);
                }
                "ADBE Time Remapping" if c.is_list(b"tdbs") => {
                    if remap_on && let Some(a) = cx.plain(&mn, c, report) {
                        s.attrs.insert(names::encode_names(&[&mn]).into(), a);
                    }
                }
                LAYER_STYLES if c.is_list(b"tdgp") => cx.layer_styles(c, s, report),
                // Some of a mesh layer's Material Options are its Compositing
                // Options: those here are hidden, and not its.
                "ADBE Material Options Group" if shape.is_some() => {
                    for (m, p) in items(c) {
                        if !mesh::all().any(|x| x.ae == [mesh::COMPOSITING, &m]) {
                            cx.member(&m, p, &[&mn], s, report);
                        }
                    }
                }
                _ if OPTION_GROUPS.contains(&mn.as_str()) && c.is_list(b"tdgp") => {
                    cx.group(c, &[&mn], s, report);
                }
                mesh::MATERIALS if shape.is_some() => cx.materials(c, s, report),
                // The options of the other shapes are there too, hidden.
                _ if shape.is_some() && mesh::all().any(|m| m.ae[0] == mn) => {
                    if mn == mesh::COMPOSITING
                        || shape.is_some_and(|s| mesh::groups(s).contains(&mn.as_str()))
                    {
                        cx.group(c, &[&mn], s, report);
                    }
                }
                // A mesh layer's without a displacement map.
                "ADBE Displacement Options" if hidden(c) => {}
                // Every 3D model's: nothing to lose while it is as AE adds it.
                mesh::COMPOSITING | "ADBE3D Material Parade" if all_on(c) => {}
                // Anything else, when it holds a value.
                _ if !holds_values(c) => {}
                _ => unsupported(report, layer_path, Some(&mn), NOT_READ_YET),
            }
        }
        let separated = props.separated;
        if separated {
            set(s, "transform:separate_dimensions", Value::Bool(true));
        }
        // AE leaves out a camera's zoom when it is the comp's default.
        let zoom = (info.kind == "camera").then(|| {
            let key = names::encode_names(&["ADBE Camera Options Group", "ADBE Camera Zoom"]);
            let stored = s.attrs.get(&key).and_then(|a| {
                a.value
                    .as_ref()
                    .or_else(|| a.keyframes.values().next().map(|k| &k.value))
                    .and_then(Value::as_f64)
            });
            stored.unwrap_or_else(|| {
                let zoom = comp.default_zoom();
                s.attrs
                    .insert(key.into(), AttrSpec::with_value(Value::Float(zoom)));
                zoom
            })
        });
        // And its focus distance (the comp's default zoom) and aperture,
        // which BAE's defaults (for a 1920-wide comp) would replace.
        if info.kind == "camera" {
            for (mn, v) in [
                ("ADBE Camera Focus Distance", comp.default_zoom()),
                ("ADBE Camera Aperture", DEFAULT_APERTURE),
            ] {
                let key = names::encode_names(&["ADBE Camera Options Group", mn]);
                s.attrs
                    .entry(key.into())
                    .or_insert_with(|| AttrSpec::with_value(Value::Float(v)));
            }
        }
        // The anchor point of a layer with a source (a null's is a solid) is
        // stored as a fraction of the source's size (x of the width, y and z
        // of the height); text, shapes, cameras and lights have none and keep
        // it in pixels.
        let source_size = source.and_then(|src| {
            src.footage
                .as_ref()
                .map(|f| (f.width, f.height))
                .or(src.size)
        });
        for mn in TRANSFORM {
            let key = names::encode_names(&["ADBE Transform Group", mn]);
            let units = match (*mn, source_size) {
                // An audio layer's: a fraction of no picture (0 × 0).
                ("ADBE Anchor Point", Some((w, h)))
                    if matches!(
                        info.kind,
                        "solid" | "adjustment" | "footage" | "pre_comp" | "audio" | "null"
                    ) =>
                {
                    [f64::from(w), f64::from(h), f64::from(h)]
                }
                _ if PERCENT_AS_FRACTION.contains(mn) => [100.0; 3],
                _ => [1.0; 3],
            };
            if props.transform.get(*mn).is_some_and(|raw| raw.unlinked) {
                set(s, &format!("{key}{UNLINKED}"), Value::Bool(true));
            }
            let attr = match props.transform.remove(*mn) {
                Some(raw) => raw.into_attr(mn, units, &clock, info, report, layer_path),
                None => {
                    default_transform(mn, info, source, comp_size, zoom).map(AttrSpec::with_value)
                }
            };
            if let Some(a) = attr {
                s.attrs.insert(key.into(), a);
            }
        }
        if separated {
            // The combined Position AE reports: its parts (their first values).
            let part = |i: usize| -> f64 {
                let key =
                    names::encode_names(&["ADBE Transform Group", &format!("ADBE Position_{i}")]);
                s.attrs
                    .get(&key)
                    .and_then(|a| {
                        a.value
                            .clone()
                            .or_else(|| a.keyframes.values().next().map(|k| k.value.clone()))
                    })
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0)
            };
            let combined = Value::Vec3([part(0), part(1), part(2)]);
            s.attrs.insert(
                names::encode_names(&["ADBE Transform Group", "ADBE Position"]).into(),
                AttrSpec::with_value(combined),
            );
        }
        // A pre-comp layer's Essential Properties (its values for what the
        // comp publishes).
        if let Some(src) = source
            && let Some(controllers) = self.controllers.get(&src.id)
            && let Some(root) = list.list_child(b"tdgp")
        {
            self.overrides(root, src.id, controllers, &cx, s, report);
        }
        let mut children = Vec::new();
        if !markers.is_empty() {
            children.push(container("markers", markers));
        }
        // Shape layers: their contents.
        if let Some(root) = list
            .list_child(b"tdgp")
            .and_then(|root| root.group_item("ADBE Root Vectors Group"))
        {
            let contents = shape_contents(root, &cx, report);
            if !contents.is_empty() {
                children.push(container("contents", contents));
            }
        }
        // Masks: a sourced layer's are a fraction of the source's size, text
        // and shape layers' in pixels. Their ids name them for text paths.
        let (mut masks, mask_ids) = match list
            .list_child(b"tdgp")
            .and_then(|root| root.group_item("ADBE Mask Parade"))
        {
            Some(parade) => {
                let units = source_size.map_or((1.0, 1.0), |(w, h)| (f64::from(w), f64::from(h)));
                masks(parade, units, &clock, info, layer_path, report)
            }
            None => (Vec::new(), Vec::new()),
        };
        // Where one is not a mask's place, kept for writing it back.
        for (place, mask) in masks.iter_mut().enumerate() {
            let id = mask_ids.iter().find(|(_, name)| *name == mask.name);
            if let Some((id, _)) = id.filter(|(id, _)| *id as usize != place + 1) {
                set(&mut mask.spec, MASK_ID, Value::Int(i64::from(*id)));
            }
        }
        // Text: Source Text, Path Options, More Options, animators.
        if info.kind == "text"
            && let Some(text) = list
                .list_child(b"tdgp")
                .and_then(|root| root.group_item("ADBE Text Properties"))
        {
            let animators = read_text(text, &clock, info, layer_path, &mask_ids, s, report);
            if !animators.is_empty() {
                children.push(container("animators", animators));
            }
        }
        if !masks.is_empty() {
            children.push(container("masks", masks));
        }
        // Motion trackers.
        if let Some(group) = list
            .list_child(b"tdgp")
            .and_then(|root| root.group_item("ADBE MTrackers"))
        {
            let trackers = trackers::read(group, &cx, &layer_ref, report);
            if !trackers.is_empty() {
                children.push(container(trackers::FOLDER, trackers));
            }
        }
        // Effects: points are a fraction of the size of the image they work on
        // (the source's, or the comp's: text, shapes and collapsed layers).
        if let Some(parade) = list
            .list_child(b"tdgp")
            .and_then(|root| root.group_item("ADBE Effect Parade"))
        {
            let (w, h) = source_size
                .filter(|_| {
                    !bae_model::effect::effects_in_comp_space(info.kind, info.flags.collapse)
                })
                .unwrap_or(comp_size);
            let fx = Effects {
                types: &self.param_types,
                defs: &self.pseudo,
                unset: &self.unset,
                layer_path,
                size: [f64::from(w), f64::from(h), f64::from(h)],
                layer_ref: &layer_ref,
                masks: &mask_ids,
                clock: &clock,
                layer: info,
            };
            let effects = fx.read(parade, report);
            if !effects.is_empty() {
                children.push(container("effects", effects));
            }
        }
        PrimTree {
            name: name.to_owned(),
            spec,
            children,
        }
    }
}

// ---------------------------------------------------------------- text

/// The items of a property group: (matchName, chunk) pairs, without the
/// closing "ADBE Group End".
fn items<'c>(group: &'c Chunk<'c>) -> Vec<(String, &'c Chunk<'c>)> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for c in &group.children {
        if c.is(b"tdmn") {
            let mn = Fields(c.data).cstr(0, c.data.len());
            current = (mn != "ADBE Group End").then_some(mn);
        } else if c.list.is_some()
            // The Essential Properties header comes before their group.
            && !c.is_list(b"OvG2")
            && let Some(mn) = current.take()
        {
            out.push((mn, c));
        }
    }
    out
}

/// Whether a property or group holds a value: keys, an expression, or a
/// stored number (placeholders keep 4 empty bytes).
fn holds_values(c: &Chunk<'_>) -> bool {
    if c.is_list(b"tdbs") {
        let raw = raw_prop(c);
        return raw.expression.is_some()
            || raw
                .keys
                .is_some_and(|(h, _)| Fields(h).u32(8).unwrap_or(0) > 0)
            || raw.cdat.is_some_and(|d| d.len() >= 8);
    }
    items(c).iter().any(|(_, k)| holds_values(k))
}

/// Whether every property in the group is 1, without keys or an expression.
fn all_on(c: &Chunk<'_>) -> bool {
    if c.is_list(b"tdbs") {
        let raw = raw_prop(c);
        let on = raw.cdat.is_some_and(|d| doubles(d, 1) == [1.0]);
        return on && raw.expression.is_none() && raw.keys.is_none();
    }
    items(c).iter().all(|(_, k)| all_on(k))
}

/// A group's name (`tdsn`), unless it is AE's default ("-_0_/-").
fn group_name(group: &Chunk<'_>) -> Option<String> {
    group
        .child(b"tdsn")
        .and_then(|n| {
            // Older files: a NUL-terminated string.
            nested_utf8(n.data).or_else(|| {
                let end = n.data.iter().position(|b| *b == 0)?;
                Some(std::str::from_utf8(&n.data[..end]).ok()?.to_owned())
            })
        })
        .filter(|n| !n.is_empty() && n != "-_0_/-")
}

/// A property AE hides (`tdsb` bit 1).
fn hidden(tdbs: &Chunk<'_>) -> bool {
    tdbs.child(b"tdsb")
        .and_then(|sb| Fields(sb.data).u32(0))
        .is_some_and(|f| f & 2 != 0)
}

/// A group's switch (`tdsb` bit 0).
fn group_enabled(group: &Chunk<'_>) -> bool {
    group
        .child(b"tdsb")
        .is_none_or(|sb| Fields(sb.data).u32(0).unwrap_or(1) & 1 != 0)
}

/// What the property readers share.
struct PropContext<'r> {
    clock: &'r Clock,
    layer: &'r LayerInfo,
    path: &'r str,
}

impl PropContext<'_> {
    /// A property stored as AE shows it: numbers, 2D and 3D values, colors
    /// (ARGB 0–255 in the file).
    fn plain(&self, mn: &str, tdbs: &Chunk<'_>, report: &mut Vec<ReportItem>) -> Option<AttrSpec> {
        let raw = raw_prop(tdbs);
        let (units, ty) = match raw.dims() {
            4 => ([1.0 / 255.0; 3], PARAM_COLOR),
            2 => ([1.0; 3], PARAM_POINT),
            _ => ([1.0; 3], 0),
        };
        raw.into_attr(mn, units, self.clock, self.layer, report, self.path)
            .map(|a| reshape(a, ty))
    }

    /// Every property in a group (and its subgroups), named from `prefix`.
    fn group(
        &self,
        group: &Chunk<'_>,
        prefix: &[&str],
        spec: &mut PrimSpec,
        report: &mut Vec<ReportItem>,
    ) {
        for (mn, c) in items(group) {
            self.member(&mn, c, prefix, spec, report);
        }
    }

    /// A layer's Layer Styles (AE 26.2.1, tests/aep/t27): AE keeps the group
    /// on every layer, hidden (`tdsb` bit 1) without styles. Shown, it says
    /// whether the group is on (bit 0) as the value of `ADBE Layer Styles`,
    /// each style added whether it is on as the value of its group
    /// (`dropShadow/enabled` …), then their properties as `group` reads
    /// them. A style not added is left out (AE keeps its group hidden).
    fn layer_styles(&self, group: &Chunk<'_>, spec: &mut PrimSpec, report: &mut Vec<ReportItem>) {
        let flags = |g: &Chunk<'_>| {
            g.child(b"tdsb")
                .and_then(|sb| Fields(sb.data).u32(0))
                .unwrap_or(3)
        };
        let shown = flags(group);
        if shown & 2 != 0 {
            return;
        }
        set(
            spec,
            &names::encode_names(&[LAYER_STYLES]),
            Value::Bool(shown & 1 != 0),
        );
        for (mn, c) in items(group) {
            if mn.ends_with("/enabled") && c.is_list(b"tdgp") {
                let style = flags(c);
                if style & 2 != 0 {
                    continue;
                }
                set(
                    spec,
                    &names::encode_names(&[LAYER_STYLES, &mn]),
                    Value::Bool(style & 1 != 0),
                );
            }
            self.member(&mn, c, &[LAYER_STYLES], spec, report);
        }
    }

    /// A mesh layer's Material Assignment: its one material's properties. A
    /// texture's (`mtov` names one) are hidden without one, and not read.
    fn materials(&self, group: &Chunk<'_>, spec: &mut PrimSpec, report: &mut Vec<ReportItem>) {
        let none = |c: &Chunk<'_>| Fields(c.data).u32(0) == Some(u32::MAX);
        if group.child(b"mtov").is_some_and(|c| !none(c)) {
            unsupported(report, self.path, Some("texture"), NOT_READ_YET);
        }
        for (material, c) in items(group) {
            for (mn, p) in items(c) {
                if !hidden(p) {
                    self.member(&mn, p, &[mesh::MATERIALS, &material], spec, report);
                }
            }
        }
    }

    /// A member of a group the property readers read (`group`).
    fn member(
        &self,
        mn: &str,
        c: &Chunk<'_>,
        prefix: &[&str],
        spec: &mut PrimSpec,
        report: &mut Vec<ReportItem>,
    ) {
        let mut at = prefix.to_vec();
        at.push(mn);
        if c.is_list(b"tdbs") {
            if unlinked(c) {
                set(
                    spec,
                    &format!("{}{UNLINKED}", names::encode_names(&at)),
                    Value::Bool(true),
                );
            }
            if let Some(a) = self.plain(mn, c, report) {
                spec.attrs.insert(names::encode_names(&at).into(), a);
            }
        } else if c.is_list(b"tdgp") {
            self.group(c, &at, spec, report);
        } else if c.is_list(b"GCst") && prefix[0] == LAYER_STYLES {
            // A style's gradient: as a shape's, in one list.
            let list = |g: GradientColors| Value::FloatList(g.to_style());
            let values: Vec<_> = gradients(c).into_iter().map(|g| g.map(list)).collect();
            let attr = c.list_child(b"tdbs").and_then(|tdbs| {
                split_property(tdbs, &values, self.clock, self.layer, self.path, mn, report)
            });
            if let Some(a) = attr {
                spec.attrs.insert(names::encode_names(&at).into(), a);
            }
        } else {
            unsupported(report, self.path, Some(mn), NOT_READ_YET);
        }
    }
}

/// A text layer's `ADBE Text Properties`; returns its animators. `masks`:
/// the layer's mask ids and prim names (the text path is one of them).
fn read_text(
    group: &Chunk<'_>,
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    masks: &[(u32, String)],
    spec: &mut PrimSpec,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    let cx = PropContext { clock, layer, path };
    let mut animators = Vec::new();
    for (mn, c) in items(group) {
        match mn.as_str() {
            "ADBE Text Document" if c.is_list(b"btds") => {
                if let Some(a) = source_text(c, clock, layer, path, report) {
                    let key = names::encode_names(&["ADBE Text Properties", &mn]);
                    spec.attrs.insert(key.into(), a);
                }
            }
            "ADBE Text Path Options" if c.is_list(b"tdgp") => {
                for (m, p) in items(c) {
                    let key = names::encode_names(&["ADBE Text Properties", &mn, &m]);
                    if m != "ADBE Text Path" {
                        if let Some(a) = p
                            .is_list(b"tdbs")
                            .then(|| cx.plain(&m, p, report))
                            .flatten()
                        {
                            spec.attrs.insert(key.into(), a);
                        }
                        continue;
                    }
                    // The path: a mask, by its id (0: none).
                    let id = p
                        .child(b"tdli")
                        .and_then(|t| Fields(t.data).u32(0))
                        .unwrap_or(0);
                    if id == 0 {
                        continue;
                    }
                    let mask = masks.iter().find(|(i, _)| *i == id).and_then(|(_, name)| {
                        bae_model::PrimPath::new(&format!("{path}/masks/{name}")).ok()
                    });
                    match mask {
                        Some(m) => {
                            spec.attrs
                                .insert(key.into(), AttrSpec::with_value(Value::PrimRef(m)));
                        }
                        None => unsupported(report, path, Some(&m), NOT_READ_YET),
                    }
                }
            }
            "ADBE Text More Options" if c.is_list(b"tdgp") => {
                cx.group(c, &["ADBE Text Properties", &mn], spec, report);
            }
            "ADBE Text Animators" if c.is_list(b"tdgp") => {
                animators = text_animators(c, &cx, report);
            }
            _ => unsupported(report, path, Some(&mn), NOT_READ_YET),
        }
    }
    animators
}

/// Text animators: their properties and selectors.
fn text_animators(
    group: &Chunk<'_>,
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    let mut out: Vec<PrimTree> = Vec::new();
    for (mn, a) in items(group) {
        if mn != "ADBE Text Animator" || !a.is_list(b"tdgp") {
            unsupported(report, cx.path, Some(&mn), NOT_READ_YET);
            continue;
        }
        let animator = text_animator(a, &out, cx, report);
        out.push(animator);
    }
    out
}

/// One text animator (`a`: its group) named apart from `taken`.
fn text_animator(
    a: &Chunk<'_>,
    taken: &[PrimTree],
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> PrimTree {
    let mn = "ADBE Text Animator".to_owned();
    let display = group_name(a).unwrap_or_else(|| format!("Animator {}", taken.len() + 1));
    let name = unique_name(&sanitize(&display, "animator"), |n| {
        taken.iter().any(|t| t.name == n)
    });
    let path = format!("{}/animators/{name}", cx.path);
    let at = PropContext { path: &path, ..*cx };
    let mut spec = PrimSpec::def(PrimType::TEXT_ANIMATOR);
    set(&mut spec, "match_name", Value::String(mn.clone()));
    set(&mut spec, "name", Value::String(display));
    set(&mut spec, "enabled", Value::Bool(group_enabled(a)));
    let mut selectors: Vec<PrimTree> = Vec::new();
    for (m, c) in items(a) {
        match m.as_str() {
            // AE lists every property an animator can have; the ones nobody
            // added are hidden (`tdsb` bit 1), and AE drops their expressions.
            // A property added at its default value (Fill Hue 0°) is visible
            // and kept. Only without a `tdsb` is a property at the value AE
            // gives one nobody added taken as not added.
            "ADBE Text Animator Properties" if c.is_list(b"tdgp") => {
                for (p, pc) in items(c) {
                    if hidden(pc) {
                        continue;
                    }
                    at.member(&p, pc, &[&m], &mut spec, report);
                    let key = names::encode_names(&[m.as_str(), p.as_str()]);
                    if pc.child(b"tdsb").is_none()
                        && let Some(a) = spec.attrs.get(&key)
                        && let Some(map) = names::decode(&key)
                            .and_then(|path| crate::mapping::property("TextAnimator", &path))
                        && !crate::import::is_authored(a)
                        && crate::import::is_animator_default(map.attr, a)
                    {
                        spec.attrs.remove(&key);
                    }
                }
            }
            "ADBE Text Selectors" if c.is_list(b"tdgp") => {
                for (sm, sel) in items(c) {
                    let display = group_name(sel).unwrap_or_else(|| sm.clone());
                    let name = unique_name(&sanitize(&display, "selector"), |n| {
                        selectors.iter().any(|t| t.name == n)
                    });
                    let path = format!("{path}/selectors/{name}");
                    let mut s = PrimSpec::def(PrimType::TEXT_SELECTOR);
                    set(&mut s, "match_name", Value::String(sm.clone()));
                    set(&mut s, "name", Value::String(display));
                    set(&mut s, "enabled", Value::Bool(group_enabled(sel)));
                    PropContext { path: &path, ..*cx }.group(sel, &[], &mut s, report);
                    selectors.push(PrimTree {
                        name,
                        spec: s,
                        children: Vec::new(),
                    });
                }
            }
            _ => unsupported(report, &path, Some(&m), NOT_READ_YET),
        }
    }
    let mut children = Vec::new();
    if !selectors.is_empty() {
        children.push(container("selectors", selectors));
    }
    PrimTree {
        name,
        spec,
        children,
    }
}

/// Source Text (`btds`): key times in the `tdbs`, the documents (one per key,
/// or the static one) in the `btdk`.
fn source_text(
    btds: &Chunk<'_>,
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    report: &mut Vec<ReportItem>,
) -> Option<AttrSpec> {
    const MN: &str = "ADBE Text Document";
    let raw = btds.list_child(b"tdbs").map(raw_prop);
    let mut spec = AttrSpec {
        expression: raw.as_ref().and_then(|r| r.expression.clone()),
        ..Default::default()
    };
    let (docs, notes) = match btds
        .list_child(b"btdk")
        .ok_or("no text data")
        .and_then(|b| crate::aep_text::documents(b.data))
    {
        Ok(d) => d,
        // An animation preset's Source Text may be its expression alone.
        Err("no text document") if spec.expression.is_some() => return Some(spec),
        Err(_) => {
            unsupported(report, path, Some(MN), NOT_READ_YET);
            return None;
        }
    };
    for what in notes {
        unsupported(report, path, Some(what), NOT_READ_YET);
    }
    let keys = raw.as_ref().and_then(|r| r.keys);
    let count = keys.map_or(0, |(h, _)| Fields(h).u32(8).unwrap_or(0) as usize);
    let doc = |d: &bae_model::TextDocument| Value::TextDocument(Box::new(d.clone()));
    if count == 0 {
        spec.value = docs.first().map(doc);
        return Some(spec);
    }
    let (header, data) = keys?;
    let clock = &raw.as_ref()?.clock(clock);
    let size = Fields(header).u32(16).unwrap_or(0) as usize;
    if size < 8 || data.len() < size * count || docs.len() < count {
        unsupported(
            report,
            path,
            Some(MN),
            "keyframes stored in a way BAE cannot read yet",
        );
        return None;
    }
    for (k, d) in docs.iter().take(count).enumerate() {
        let item = Fields(&data[k * size..(k + 1) * size]);
        let (interp_in, interp_out, flags, label) = key_header(&item);
        spec.keyframes.insert(
            key_time(item.i32(0).unwrap_or(0), flags.roving, clock, layer),
            Keyframe {
                value: doc(d),
                interp_in,
                interp_out,
                ease_in: vec![ease(0.0, 0.0, 1.0)],
                ease_out: vec![ease(0.0, 0.0, 1.0)],
                spatial_in: None,
                spatial_out: None,
                flags,
                label,
            },
        );
    }
    Some(spec)
}

// ---------------------------------------------------------------- essential graphics

/// One property a comp publishes: a controller of its Essential Graphics
/// list (`CCtl` in `CIF3`).
#[derive(Debug, Clone)]
struct Controller {
    uuid: String,
    name: String,
    /// Its entry's prim name in the interchange list.
    entry: String,
    /// The property: the comp and the layer it is in, by their ids (AE lets a
    /// comp publish properties of the comps in it), and the matchNames down to
    /// it (with the index into indexed groups such as the Effect Parade).
    comp: Option<u32>,
    layer: Option<u32>,
    path: Vec<(Option<u32>, String)>,
}

/// The property that holds a media layer's replacement.
const MEDIA: &str = "ADBE Layer Source Alternate";
/// AE's "no index" in a property path.
const NO_INDEX: u64 = 0xFFFF_FFFF;

/// A comp's Essential Graphics list: `CIF3` (AE 26), or as earlier versions
/// have it (AE 26 writes those too, without groups and comments).
fn essential_list<'c>(comp: &'c Chunk<'c>) -> Option<&'c Chunk<'c>> {
    let lists: [&[u8; 4]; 3] = [b"CIF3", b"CIF2", b"CIFO"];
    lists.into_iter().find_map(|tag| comp.list_child(tag))
}

/// Its controllers, in order. Each names its property by a layer id and a
/// JSON path: `{"0":{"index":4294967295,"matchName":"ADBE Effect Parade"},
/// "1":{"index":0,"matchName":"ADBE Fill"},…}`.
fn controllers(comp: &Chunk<'_>) -> Vec<Controller> {
    let mut out = Vec::new();
    for c in essential_list(comp)
        .map_or(&[][..], |l| &l.children[..])
        .iter()
        .filter(|c| c.is_list(b"CCtl"))
    {
        let Some(prp) = c.list_child(b"CPrp") else {
            continue;
        };
        let (uuid, name) = controller_id(c);
        let json: serde_json::Value = prp
            .utf8()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        let mut steps: Vec<(usize, Option<u32>, String)> = json
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| {
                        let index = v["index"].as_u64()?;
                        Some((
                            k.parse().ok()?,
                            (index != NO_INDEX).then_some(index as u32),
                            v["matchName"].as_str()?.to_owned(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        steps.cold_sort_by_key(|(k, _, _)| *k);
        out.push(Controller {
            uuid,
            name,
            entry: format!("Property_{}", out.len() + 1),
            comp: prp.child(b"CCId").and_then(|k| Fields(k.data).u32(0)),
            layer: prp.child(b"CLId").and_then(|k| Fields(k.data).u32(0)),
            path: steps.into_iter().map(|(_, i, m)| (i, m)).collect(),
        });
    }
    out
}

/// A list entry's id and its name (a comment's text).
fn controller_id(c: &Chunk<'_>) -> (String, String) {
    let name = c.list_child(b"CpS2").and_then(|n| n.utf8());
    let uuid = c
        .children
        .iter()
        .filter(|k| k.is(b"Utf8"))
        .map(|k| String::from_utf8_lossy(k.data).into_owned())
        .find(|u| is_uuid(u));
    (uuid.unwrap_or_default(), name.unwrap_or_default())
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.matches('-').count() == 4
}

/// One entry of the list, in the file's order.
struct ListEntry {
    uuid: String,
    name: String,
    kind: EntryKind,
}

enum EntryKind {
    /// Its place among the [`controllers`].
    Property(usize),
    /// The ids of its members, which follow it in the list.
    Group(Vec<String>),
    Comment,
}

/// Every entry of the comp's list (`CTyp`: 8 a comment, 10 a group, others
/// a property).
fn essential_entries(comp: &Chunk<'_>) -> Vec<ListEntry> {
    let list = essential_list(comp).map_or(&[][..], |l| &l.children[..]);
    let mut properties = 0..;
    let entry = |c: &Chunk<'_>| {
        let (uuid, mut name) = controller_id(c);
        let kind = match c.child(b"CTyp").and_then(|k| Fields(k.data).u32(0)) {
            Some(8) => {
                // Its text is its value, after its type.
                let after = c.children.iter().skip_while(|k| !k.is(b"CTyp"));
                let mut texts = after.filter(|k| k.is(b"Utf8"));
                if let Some(text) = texts.next().filter(|k| !k.data.is_empty()) {
                    name = String::from_utf8_lossy(text.data).into_owned();
                }
                EntryKind::Comment
            }
            Some(10) => {
                let members = c.list_child(b"StVc").map_or(&[][..], |l| &l.children[..]);
                let ids = members.iter().filter(|k| k.is(b"Utf8"));
                EntryKind::Group(
                    ids.map(|k| String::from_utf8_lossy(k.data).into_owned())
                        .collect(),
                )
            }
            _ => {
                c.list_child(b"CPrp")?;
                EntryKind::Property(properties.next()?)
            }
        };
        Some(ListEntry { uuid, name, kind })
    };
    let entries = list.iter().filter(|c| c.is_list(b"CCtl"));
    entries.filter_map(entry).collect()
}

/// The list as prims: what a group names is in it, in its order.
fn essential_tree(
    list: &[ListEntry],
    property: &mut dyn FnMut(usize) -> Option<PrimTree>,
) -> Vec<PrimTree> {
    let grouped = |e: &ListEntry| {
        list.iter().any(
            |g| matches!(&g.kind, EntryKind::Group(m) if !e.uuid.is_empty() && m.contains(&e.uuid)),
        )
    };
    // Names number the groups and the comments, like the properties.
    let number = |e: &ListEntry| {
        let same =
            |o: &&ListEntry| std::mem::discriminant(&o.kind) == std::mem::discriminant(&e.kind);
        let before = list.iter().take_while(|o| !std::ptr::eq(*o, e));
        before.filter(same).count() + 1
    };
    let mut prim = |e: &ListEntry, members: Vec<PrimTree>| {
        let (ty, base) = match e.kind {
            EntryKind::Property(i) => return property(i),
            EntryKind::Group(_) => (PrimType::ESSENTIAL_GROUP, "Group"),
            EntryKind::Comment => (PrimType::ESSENTIAL_COMMENT, "Comment"),
        };
        let mut spec = PrimSpec::def(ty);
        set(&mut spec, "name", Value::String(e.name.clone()));
        Some(PrimTree {
            name: format!("{base}_{}", number(e)),
            spec,
            children: members,
        })
    };
    let mut out = Vec::new();
    for e in list.iter().filter(|e| !grouped(e)) {
        let mut members = Vec::new();
        if let EntryKind::Group(ids) = &e.kind {
            for id in ids {
                // AE has no groups in groups.
                let member = list
                    .iter()
                    .find(|m| m.uuid == *id && !matches!(m.kind, EntryKind::Group(_)));
                members.extend(member.and_then(|m| prim(m, Vec::new())));
            }
        }
        out.extend(prim(e, members));
    }
    out
}

/// The template's name, when the comp publishes anything.
fn template_name(comp: &Chunk<'_>) -> Option<String> {
    let list = essential_list(comp)?;
    list.list_child(b"CpS2").and_then(|n| n.utf8())
}

impl Controller {
    /// The interchange prim and attribute it publishes, from the comp it is in
    /// as read.
    fn resolve(&self, comp: &PrimTree) -> Option<(String, String)> {
        let id = Value::Int(i64::from(self.layer?));
        let layers = comp.children.iter().find(|c| c.name == "layers")?;
        let is_it = |l: &&PrimTree| {
            let own = l.spec.attrs.get(bae_model::AE_ID);
            own.is_some_and(|a| a.value.as_ref() == Some(&id))
        };
        let tree = layers.children.iter().find(is_it)?;
        let layer_path = format!("/comps/{}/layers/{}", comp.name, tree.name);
        // Item `i` of `parent`'s container `list` (effects, masks,
        // animators, selectors: in AE's order).
        fn nth<'t>(parent: &'t PrimTree, list: &str, i: u32) -> Option<&'t PrimTree> {
            parent
                .children
                .iter()
                .find(|c| c.name == list)?
                .children
                .get(i as usize)
        }
        let child = |list: &str, i: u32| nth(tree, list, i).map(|c| c.name.clone());
        let mns = |from: usize| -> Vec<&str> {
            self.path[from..].iter().map(|(_, m)| m.as_str()).collect()
        };
        // The matchNames from `from` on, none of them an indexed group.
        let plain = |from: usize| {
            self.path[from..]
                .iter()
                .all(|(i, _)| i.is_none())
                .then(|| names::encode_names(&mns(from)))
        };
        let at = |i: usize| self.path.get(i).map(|(_, m)| m.as_str());
        match self.path.first()?.1.as_str() {
            // A text animator's property, or one of its selector's: on that
            // animator or selector, named as the reader names them
            // (`text_animator`).
            "ADBE Text Properties"
                if at(1) == Some("ADBE Text Animators") && at(2) == Some("ADBE Text Animator") =>
            {
                let animator = nth(tree, "animators", self.path[2].0?)?;
                let animator_path = format!("{layer_path}/animators/{}", animator.name);
                if at(3) != Some("ADBE Text Selectors") {
                    return Some((animator_path, plain(3)?));
                }
                let selector = nth(animator, "selectors", self.path.get(4)?.0?)?;
                Some((
                    format!("{animator_path}/selectors/{}", selector.name),
                    plain(5)?,
                ))
            }
            "ADBE Effect Parade" => {
                let fx = child("effects", self.path.get(1)?.0?)?;
                // A parameter, or one of the Compositing Options.
                let key = match at(2)? {
                    "ADBE Effect Built In Params" => plain(2)?,
                    param => param_key(param)?.1,
                };
                Some((format!("{layer_path}/effects/{fx}"), key))
            }
            "ADBE Mask Parade" => {
                let mask = child("masks", self.path.get(1)?.0?)?;
                Some((
                    format!("{layer_path}/masks/{mask}"),
                    names::encode_names(&mns(2)),
                ))
            }
            // Shape contents: an item of an item …, then its property.
            "ADBE Root Vectors Group" => {
                let (mut item, mut path) = (tree, layer_path);
                let mut i = 1;
                while let Some((Some(n), _)) = self.path.get(i) {
                    item = nth(item, "contents", *n)?;
                    path = format!("{path}/contents/{}", item.name);
                    i += 1;
                    if at(i) == Some("ADBE Vectors Group") {
                        i += 1;
                    }
                }
                Some((path, plain(i)?))
            }
            // Replaceable media: what the layer shows.
            "ADBE Source Options Group" if at(1) == Some(MEDIA) => {
                Some((layer_path, "source".to_owned()))
            }
            _ if self.path.iter().all(|(i, _)| i.is_none()) => {
                Some((layer_path, names::encode_names(&mns(0))))
            }
            _ => None,
        }
    }
}

/// The entries of a layer's `ADBE Layer Overrides` in list order, those of a
/// group after it: matchName, a media property's project item (`blsi`) and
/// the property. Groups and comments have a place, and no value.
fn override_streams<'c>(
    group: &'c Chunk<'c>,
    out: &mut Vec<(String, Option<&'c Chunk<'c>>, &'c Chunk<'c>)>,
) {
    let (mut current, mut media) = (None, None);
    for c in &group.children {
        if c.is(b"tdmn") {
            let mn = Fields(c.data).cstr(0, c.data.len());
            current = (mn != "ADBE Group End").then_some(mn);
        } else if c.is(b"blsi") {
            media = Some(c);
        } else if c.list.is_some()
            && let Some(mn) = current.take()
        {
            let nested = mn == "ADBE Layer Overrides Group";
            out.push((mn, media.take(), c));
            if nested {
                override_streams(c, out);
            }
        }
    }
}

impl Reader<'_> {
    /// The sizes a layer of comp `comp` keeps points as fractions of: its
    /// source's (its anchor point; `None`: in pixels), and that or the comp's
    /// (its effects' points).
    fn layer_sizes(&self, comp: u32, layer: u32) -> Option<[Option<(u32, u32)>; 2]> {
        let it = self.item(comp)?;
        let list = it
            .chunk
            .children
            .iter()
            .filter(|c| c.is_list(b"Layr"))
            .find(|l| l.child(b"ldta").and_then(|d| Fields(d.data).u32(0)) == Some(layer))?;
        let info = LayerInfo::read(list, self);
        let source = info.source.and_then(|id| self.item(id)).and_then(|src| {
            src.footage
                .as_ref()
                .map(|f| (f.width, f.height))
                .or(src.size)
        });
        let own = source
            .filter(|_| !bae_model::effect::effects_in_comp_space(info.kind, info.flags.collapse));
        Some([source, own.or(it.size)])
    }

    /// A pre-comp layer's values for its comp's published properties
    /// (`ADBE Layer Overrides`: the ids of the list's entries, then their
    /// properties in the same order, each flagged when it has a value of its
    /// own; groups hold those of their members).
    fn overrides(
        &self,
        root: &Chunk<'_>,
        comp: u32,
        controllers: &[Controller],
        cx: &PropContext<'_>,
        spec: &mut PrimSpec,
        report: &mut Vec<ReportItem>,
    ) {
        let Some(at) = root.children.iter().position(|c| {
            c.is(b"tdmn") && Fields(c.data).cstr(0, c.data.len()) == "ADBE Layer Overrides"
        }) else {
            return;
        };
        let ids: Vec<String> = root
            .children
            .get(at + 1)
            .filter(|c| c.is_list(b"OvG2"))
            .map(|o| {
                o.children
                    .iter()
                    .filter(|p| p.is_list(b"CPrp"))
                    .filter_map(|p| p.utf8())
                    .collect()
            })
            .unwrap_or_default();
        let Some(group) = root.children.get(at + 2).filter(|c| c.is_list(b"tdgp")) else {
            return;
        };
        let mut streams = Vec::new();
        override_streams(group, &mut streams);
        for (k, (mn, item, c)) in streams.into_iter().enumerate() {
            let Some(ctrl) = ids
                .get(k)
                .and_then(|id| controllers.iter().find(|c| c.uuid == *id))
            else {
                continue;
            };
            let flags = c
                .child(b"tdsb")
                .or_else(|| c.list_child(b"tdbs").and_then(|t| t.child(b"tdsb")))
                .and_then(|f| Fields(f.data).u32(0))
                .unwrap_or(0);
            if flags & 1 == 0 {
                continue;
            }
            let attr = format!("{}{}", bae_model::essential::OVERRIDE_PREFIX, ctrl.entry);
            let [source_size, size] = ctrl
                .layer
                .and_then(|l| {
                    let comps = [ctrl.comp, Some(comp)].into_iter().flatten();
                    comps.filter_map(|c| self.layer_sizes(c, l)).next()
                })
                .unwrap_or_default()
                .map(|size| {
                    size.map_or([1.0; 3], |(w, h)| {
                        [f64::from(w), f64::from(h), f64::from(h)]
                    })
                });
            let value = if let Some(id) = item {
                Fields(id.data)
                    .u32(0)
                    .and_then(|id| self.item(id))
                    .and_then(|i| bae_model::PrimPath::new(&i.path).ok())
                    .map(|p| AttrSpec::with_value(Value::PrimRef(p)))
            } else if c.is_list(b"btds") {
                source_text(c, cx.clock, cx.layer, cx.path, report)
            } else if let Some(t) = self.param_types.get(&mn) {
                // An effect parameter.
                let units = match *t {
                    PARAM_COLOR => [1.0 / 255.0; 3],
                    PARAM_POINT | PARAM_POINT_3D => size,
                    _ => [1.0; 3],
                };
                raw_prop(c)
                    .into_attr(&mn, units, cx.clock, cx.layer, report, cx.path)
                    .map(|a| reshape(a, *t))
            } else if mn == "ADBE Anchor Point" {
                raw_prop(c).into_attr(&mn, source_size, cx.clock, cx.layer, report, cx.path)
            } else if PERCENT_AS_FRACTION.contains(&mn.as_str()) {
                raw_prop(c).into_attr(&mn, [100.0; 3], cx.clock, cx.layer, report, cx.path)
            } else if TRANSFORM.contains(&mn.as_str()) {
                raw_prop(c).into_attr(&mn, [1.0; 3], cx.clock, cx.layer, report, cx.path)
            } else {
                cx.plain(&mn, c, report)
            };
            match value {
                Some(a) => {
                    spec.attrs.insert(attr.into(), a);
                }
                None => unsupported(report, cx.path, Some(&ctrl.name), NOT_READ_YET),
            }
        }
    }
}

// ---------------------------------------------------------------- markers

/// Markers (`mrst`): key times in the `tdbs`, per marker an `Nmrd` with a
/// header (`NmHd`: flags, parameter count, duration, label) and its strings
/// (comment, chapter, URL, frame target, cue point name, then parameter
/// names and values).
fn read_markers(
    mrst: &Chunk<'_>,
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    let raw = mrst.list_child(b"tdbs").map(raw_prop);
    let keys = raw.as_ref().and_then(|r| r.keys);
    let clock = &raw.as_ref().map_or(*clock, |r| r.clock(clock));
    let count = keys.map_or(0, |(h, _)| Fields(h).u32(8).unwrap_or(0) as usize);
    let size = keys.map_or(0, |(h, _)| Fields(h).u32(16).unwrap_or(0) as usize);
    let records: Vec<&Chunk<'_>> = mrst
        .list_child(b"mrky")
        .map(|m| m.children.iter().filter(|c| c.is_list(b"Nmrd")).collect())
        .unwrap_or_default();
    let data = keys.map_or(&[][..], |(_, d)| d);
    if count == 0 {
        return Vec::new();
    }
    if size < 4 || data.len() < size * count || records.len() < count {
        unsupported(report, path, Some("ADBE Marker"), NOT_READ_YET);
        return Vec::new();
    }
    let mut out = Vec::new();
    for (k, record) in records.iter().take(count).enumerate() {
        let ticks = Fields(&data[k * size..]).i32(0).unwrap_or(0);
        let head = Fields(record.child(b"NmHd").map_or(&[][..], |h| h.data));
        let strings: Vec<String> = record
            .children
            .iter()
            .filter(|c| c.is(b"Utf8"))
            .map(|c| String::from_utf8_lossy(c.data).into_owned())
            .collect();
        let mut spec = PrimSpec::def(PrimType::MARKER);
        let s = &mut spec;
        set(s, "time", Value::Time(key_time(ticks, false, clock, layer)));
        set(s, "duration", time(head.ratio(8, 12).unwrap_or(0.0)));
        for (attr, text) in [
            "comment",
            "chapter",
            "url",
            "frame_target",
            "cue_point_name",
        ]
        .iter()
        .zip(&strings)
        {
            if !text.is_empty() {
                set(s, attr, Value::String(text.clone()));
            }
        }
        // Flags: 1 a navigation (not event) cue point, 2 a protected region.
        let flags = head.u8(3).unwrap_or(0);
        if flags & 1 == 0 {
            set(s, "ae:eventCuePoint", Value::Bool(true));
        }
        if flags & 2 != 0 {
            set(s, "protected_region", Value::Bool(true));
        }
        if let Some(label) = head.u8(16).filter(|l| *l != 0) {
            set(s, "label", Value::Int(i64::from(label)));
        }
        let params = head.u32(4).unwrap_or(0) as usize;
        for pair in strings.get(5..).unwrap_or(&[]).chunks(2).take(params) {
            if let [key, value] = pair {
                let attr = format!("ae:param:{}", names::encode_segment(key));
                set(s, &attr, Value::String(value.clone()));
            }
        }
        out.push(PrimTree {
            name: format!("marker_{}", k + 1),
            spec,
            children: Vec::new(),
        });
    }
    out
}

// ---------------------------------------------------------------- shapes

/// Shape operators' tokens (as the export script names them).
const SHAPE_OPERATORS: &[(&str, &str)] = &[
    ("Merge", "merge"),
    ("Offset", "offset"),
    ("PB", "pucker_bloat"),
    ("Repeater", "repeater"),
    ("RC", "round_corners"),
    ("Trim", "trim"),
    ("Twist", "twist"),
    ("Roughen", "wiggle_paths"),
    ("Wiggler", "wiggle_transform"),
    ("Zigzag", "zig_zag"),
];

/// A shape layer's contents (`ADBE Root Vectors Group`, or a group's
/// `ADBE Vectors Group`): groups, paths, fills, strokes, operators.
fn shape_contents(
    group: &Chunk<'_>,
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    let mut out: Vec<PrimTree> = Vec::new();
    for (mn, c) in items(group) {
        if let Some(item) = shape_item(&mn, c, &out, cx, report) {
            out.push(item);
        }
    }
    out
}

/// One shape item (group, path, fill, operator …) named apart from `taken`.
fn shape_item(
    mn: &str,
    c: &Chunk<'_>,
    taken: &[PrimTree],
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> Option<PrimTree> {
    let mn = mn.to_owned();
    let operator = mn.strip_prefix("ADBE Vector Filter - ");
    let ty = match mn.as_str() {
        "ADBE Vector Group" => PrimType::SHAPE_GROUP,
        "ADBE Vector Shape - Group" => PrimType::PATH,
        "ADBE Vector Shape - Rect" => PrimType::RECT,
        "ADBE Vector Shape - Ellipse" => PrimType::ELLIPSE,
        "ADBE Vector Shape - Star" => PrimType::STAR,
        "ADBE Vector Graphic - Fill" => PrimType::FILL,
        "ADBE Vector Graphic - Stroke" => PrimType::STROKE,
        "ADBE Vector Graphic - G-Fill" => PrimType::GRADIENT_FILL,
        "ADBE Vector Graphic - G-Stroke" => PrimType::GRADIENT_STROKE,
        _ if operator.is_some() => PrimType::SHAPE_OPERATOR,
        _ => {
            unsupported(report, cx.path, Some(&mn), NOT_READ_YET);
            return None;
        }
    };
    if !c.is_list(b"tdgp") {
        unsupported(report, cx.path, Some(&mn), NOT_READ_YET);
        return None;
    }
    let display = group_name(c).unwrap_or_else(|| mn.clone());
    let name = unique_name(&sanitize(&display, "item"), |n| {
        taken.iter().any(|t| t.name == n)
    });
    let path = format!("{}/contents/{name}", cx.path);
    let at = PropContext { path: &path, ..*cx };
    let mut spec = PrimSpec::def(ty);
    set(&mut spec, "match_name", Value::String(mn.clone()));
    set(&mut spec, "name", Value::String(display));
    set(&mut spec, "enabled", Value::Bool(group_enabled(c)));
    if let Some(op) = operator {
        let token = SHAPE_OPERATORS
            .iter()
            .find(|(m, _)| *m == op)
            .map_or(mn.as_str(), |(_, t)| t);
        set(&mut spec, "operator", Value::Enum(token.into()));
    }
    let mut children = Vec::new();
    for (m, p) in items(c) {
        match m.as_str() {
            "ADBE Vectors Group" if p.is_list(b"tdgp") => {
                let inner = shape_contents(p, &at, report);
                if !inner.is_empty() {
                    children.push(container("contents", inner));
                }
            }
            // Paths in shape layers are in the layer's pixels.
            "ADBE Vector Shape" if p.is_list(b"om-s") => {
                if roto_bezier(p) {
                    set(&mut spec, "ae:rotoBezier", Value::Bool(true));
                }
                let a = shape_property(p, (1.0, 1.0), cx.clock, cx.layer, &path, &m, report);
                if let Some(a) = a {
                    spec.attrs.insert(names::encode_names(&[&m]).into(), a);
                }
            }
            "ADBE Vector Grad Colors" if p.is_list(b"GCst") => {
                if let Some((a, stops, opacity)) =
                    gradient_colors(p, cx.clock, cx.layer, &path, report)
                {
                    spec.attrs.insert(names::encode_names(&[&m]).into(), a);
                    set(
                        &mut spec,
                        crate::export::GRAD_STOPS,
                        Value::Int(stops as i64),
                    );
                    if opacity > 0 {
                        set(
                            &mut spec,
                            crate::export::GRAD_OPACITY_STOPS,
                            Value::Int(opacity as i64),
                        );
                    }
                }
            }
            _ if p.is_list(b"tdbs") => {
                if unlinked(p) {
                    set(
                        &mut spec,
                        &format!("{}{UNLINKED}", names::encode_names(&[&m])),
                        Value::Bool(true),
                    );
                }
                if let Some(a) = at.plain(&m, p, report) {
                    spec.attrs.insert(names::encode_names(&[&m]).into(), a);
                }
            }
            // Dashes and gaps not added are hidden, whatever they hold.
            "ADBE Vector Stroke Dashes" if p.is_list(b"tdgp") => {
                for (d, value) in items(p) {
                    if !hidden(value) {
                        at.member(&d, value, &[&m], &mut spec, report);
                    }
                }
            }
            _ if p.is_list(b"tdgp") => at.group(p, &[&m], &mut spec, report),
            _ => unsupported(report, &path, Some(&m), NOT_READ_YET),
        }
    }
    Some(PrimTree {
        name,
        spec,
        children,
    })
}

// ---------------------------------------------------------------- masks

/// Mask modes by their number in `mkif`.
const MASK_MODES: &[&str] = &[
    "none",
    "add",
    "subtract",
    "intersect",
    "lighten",
    "darken",
    "difference",
];
const MASK_MOTION_BLUR: &[&str] = &["same_as_layer", "off", "on"];
const MASK_FALLOFF: &[&str] = &["smooth", "linear"];

/// The masks in a layer's `ADBE Mask Parade`: `tdmn` "ADBE Mask Atom", the
/// mask's settings (`mkif`), then its property group.
/// The masks, and each one's id (`mkif`) with its prim name.
fn masks(
    parade: &Chunk<'_>,
    units: (f64, f64),
    clock: &Clock,
    layer: &LayerInfo,
    layer_path: &str,
    report: &mut Vec<ReportItem>,
) -> (Vec<PrimTree>, Vec<(u32, String)>) {
    let mut out: Vec<PrimTree> = Vec::new();
    let mut ids = Vec::new();
    let mut info: Option<&[u8]> = None;
    for c in &parade.children {
        if c.is(b"mkif") {
            info = Some(c.data);
        } else if c.is_list(b"tdgp") {
            let (tree, id) = mask(
                c,
                info.take().unwrap_or(&[]),
                &out,
                units,
                clock,
                layer,
                layer_path,
                report,
            );
            if let Some(id) = id {
                ids.push((id, tree.name.clone()));
            }
            out.push(tree);
        }
    }
    (out, ids)
}

/// One mask (its group and the `mkif` before it) named apart from `taken`,
/// and its id.
#[allow(clippy::too_many_arguments)]
fn mask(
    c: &Chunk<'_>,
    info: &[u8],
    taken: &[PrimTree],
    units: (f64, f64),
    clock: &Clock,
    layer: &LayerInfo,
    layer_path: &str,
    report: &mut Vec<ReportItem>,
) -> (PrimTree, Option<u32>) {
    let mkif = Fields(info);
    let index = taken.len() + 1;
    let display = group_name(c).unwrap_or_else(|| format!("Mask {index}"));
    let name = unique_name(&sanitize(&display, "mask"), |n| {
        taken.iter().any(|t| t.name == n)
    });
    let path = format!("{layer_path}/masks/{name}");
    let mut spec = PrimSpec::def(PrimType::MASK);
    let s = &mut spec;
    set(s, "match_name", Value::String("ADBE Mask Atom".into()));
    set(s, "name", Value::String(display));
    if let Some(m) = mkif.u32(4).and_then(|m| MASK_MODES.get(m as usize)) {
        set(s, "mode", Value::Enum((*m).into()));
    }
    set(s, "inverted", Value::Bool(mkif.u8(0).unwrap_or(0) != 0));
    set(s, "locked", Value::Bool(mkif.u8(1).unwrap_or(0) != 0));
    if let Some(b) = mkif
        .u8(2)
        .and_then(|b| MASK_MOTION_BLUR.get(usize::from(b)))
    {
        set(s, "ae:maskMotionBlur", Value::Enum((*b).into()));
    }
    if let Some(f) = mkif.u8(3).and_then(|f| MASK_FALLOFF.get(usize::from(f))) {
        set(s, "ae:maskFeatherFalloff", Value::Enum((*f).into()));
    }
    if let (Some(r), Some(g), Some(b)) = (mkif.u8(45), mkif.u8(46), mkif.u8(47)) {
        let c = |v: u8| f64::from(v) / 255.0;
        set(s, "color", Value::Color([c(r), c(g), c(b), 1.0]));
    }
    mask_properties(c, s, units, clock, layer, &path, report);
    (
        PrimTree {
            name,
            spec,
            children: Vec::new(),
        },
        mkif.u32(8),
    )
}

/// A mask's Shape, Feather, Opacity and Expansion.
fn mask_properties(
    group: &Chunk<'_>,
    spec: &mut PrimSpec,
    units: (f64, f64),
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    report: &mut Vec<ReportItem>,
) {
    let mut current: Option<String> = None;
    for c in &group.children {
        if c.is(b"tdmn") {
            let mn = Fields(c.data).cstr(0, c.data.len());
            current = (mn != "ADBE Group End").then_some(mn);
            continue;
        }
        let Some(mn) = current.take() else {
            continue;
        };
        let key = names::encode_names(&[&mn]);
        let attr = match mn.as_str() {
            "ADBE Mask Shape" if c.is_list(b"om-s") => {
                set(spec, "ae:rotoBezier", Value::Bool(roto_bezier(c)));
                shape_property(c, units, clock, layer, path, &mn, report)
            }
            "ADBE Mask Feather" | "ADBE Mask Opacity" | "ADBE Mask Offset"
                if c.is_list(b"tdbs") =>
            {
                let scale = if mn == "ADBE Mask Opacity" {
                    100.0
                } else {
                    1.0
                };
                raw_prop(c)
                    .into_attr(&mn, [scale; 3], clock, layer, report, path)
                    .map(|a| reshape(a, PARAM_POINT))
            }
            _ => {
                unsupported(report, path, Some(&mn), NOT_READ_YET);
                None
            }
        };
        if let Some(a) = attr {
            spec.attrs.insert(key.into(), a);
        }
    }
}

/// Whether a path property (`om-s`, a mask's or a shape path's) is
/// RotoBezier: its stream's `tdsb` bit 24.
fn roto_bezier(oms: &Chunk<'_>) -> bool {
    oms.list_child(b"tdbs")
        .and_then(|t| t.child(b"tdsb"))
        .and_then(|sb| Fields(sb.data).u32(0))
        .is_some_and(|f| f & 0x0100_0000 != 0)
}

/// A path property (`om-s`): its keys' times and eases are in the `tdbs`,
/// the paths themselves (one per key, or the static one) in `omks`.
fn shape_property(
    oms: &Chunk<'_>,
    units: (f64, f64),
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    mn: &str,
    report: &mut Vec<ReportItem>,
) -> Option<AttrSpec> {
    let paths: Vec<Option<Value>> = oms
        .list_child(b"omks")
        .map(|o| {
            o.children
                .iter()
                .filter(|c| c.is_list(b"shap"))
                .map(|c| bezier(c, units).map(|path| Value::Bezier(path.into())))
                .collect()
        })
        .unwrap_or_default();
    split_property(
        oms.list_child(b"tdbs")?,
        &paths,
        clock,
        layer,
        path,
        mn,
        report,
    )
}

/// A property whose values are kept apart from its keys (paths, gradient
/// colors): key times and eases in the `tdbs` (keys of 64 bytes, laid out
/// as one-dimensional keys 8 bytes further on), one value per key or the
/// static one in `values` (`None`: unreadable).
fn split_property(
    tdbs: &Chunk<'_>,
    values: &[Option<Value>],
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    mn: &str,
    report: &mut Vec<ReportItem>,
) -> Option<AttrSpec> {
    let raw = raw_prop(tdbs);
    let mut spec = AttrSpec {
        expression: raw.expression.clone(),
        ..Default::default()
    };
    let count = raw
        .keys
        .map_or(0, |(h, _)| Fields(h).u32(8).unwrap_or(0) as usize);
    let unread = |report: &mut Vec<ReportItem>| {
        unsupported(
            report,
            path,
            Some(mn),
            "keyframes stored in a way BAE cannot read yet",
        );
    };
    if count == 0 {
        match values.first() {
            Some(Some(v)) => spec.value = Some(v.clone()),
            _ => {
                unread(report);
                return None;
            }
        }
        return Some(spec);
    }
    let (header, data) = raw.keys?;
    let clock = &raw.clock(clock);
    let size = Fields(header).u32(16).unwrap_or(0) as usize;
    if size < 56 || data.len() < size * count || values.len() < count {
        unread(report);
        return None;
    }
    for (k, value) in values.iter().take(count).enumerate() {
        let Some(value) = value else {
            unread(report);
            return None;
        };
        let item = Fields(&data[k * size..(k + 1) * size]);
        let (interp_in, interp_out, flags, label) = key_header(&item);
        let at = |o: usize| item.f64(o).unwrap_or(0.0);
        spec.keyframes.insert(
            key_time(item.i32(0).unwrap_or(0), flags.roving, clock, layer),
            Keyframe {
                value: value.clone(),
                interp_in,
                interp_out,
                ease_in: vec![ease(at(24), at(32), 1.0)],
                ease_out: vec![ease(at(40), at(48), 1.0)],
                spatial_in: None,
                spatial_out: None,
                flags,
                label,
            },
        );
    }
    Some(spec)
}

/// Gradient colors (`GCst`): per key (or the static one) an XML property
/// map in `GCky` with color stops `[position, midpoint, r, g, b, 1]` and
/// opacity stops `[position, midpoint, alpha]`. They come in AE's flat
/// layout (`[position, r, g, b]` per color stop, then `[position, alpha]`
/// per opacity stop), with the midpoints after them when some is not 50 %
/// (`bae_model::gradient`); and the numbers of color stops and of opacity
/// stops before the midpoints (0: no midpoints).
fn gradient_colors(
    gcst: &Chunk<'_>,
    clock: &Clock,
    layer: &LayerInfo,
    path: &str,
    report: &mut Vec<ReportItem>,
) -> Option<(AttrSpec, usize, usize)> {
    const MN: &str = "ADBE Vector Grad Colors";
    let parsed = gradients(gcst);
    let mut all = parsed.iter().flatten();
    let first = all.next();
    let stops = first.map_or(0, |g| g.colors.len());
    let counts = |g: &GradientColors| (g.colors.len(), g.alphas.len());
    // Midpoints are kept when every key has as many stops of each kind as
    // the first (they share `color_stops` and `opacity_stops`).
    let midpoints = parsed.iter().flatten().any(GradientColors::has_midpoints);
    let keep = midpoints && first.is_some_and(|f| all.all(|g| counts(g) == counts(f)));
    if midpoints && !keep {
        unsupported(
            report,
            path,
            Some(MN),
            "gradient midpoints other than 50% are not kept when the keys have different numbers of stops",
        );
    }
    let opacity = if keep {
        first.map_or(0, |g| g.alphas.len())
    } else {
        0
    };
    let values: Vec<Option<Value>> = parsed
        .into_iter()
        .map(|g| g.map(|g| Value::FloatList(if keep { g.to_list().0 } else { g.flat() })))
        .collect();
    let attr = split_property(
        gcst.list_child(b"tdbs")?,
        &values,
        clock,
        layer,
        path,
        MN,
        report,
    )?;
    Some((attr, stops, opacity))
}

/// The gradients of a `GCst`: each key's, or the static one.
fn gradients(gcst: &Chunk<'_>) -> Vec<Option<GradientColors>> {
    let keys = gcst.list_child(b"GCky").map(|k| k.children.iter());
    let keys = keys.into_iter().flatten().filter(|c| c.is(b"Utf8"));
    keys.map(|c| gradient(&String::from_utf8_lossy(c.data)))
        .collect()
}

/// One gradient's XML. A stop's midpoint is the one of the gap after it.
fn gradient(xml: &str) -> Option<GradientColors> {
    // The float arrays after each `<key>name</key>`.
    let arrays = |key: &str| -> Vec<Vec<f64>> {
        let tag = format!("<key>{key}</key>");
        let mut out = Vec::new();
        let mut rest = xml;
        while let Some(i) = rest.find(&tag) {
            rest = &rest[i + tag.len()..];
            let end = rest.find("</array>").unwrap_or(rest.len());
            let values: Vec<f64> = rest[..end]
                .split("<float>")
                .skip(1)
                .filter_map(|v| v.split("</float>").next()?.trim().parse().ok())
                .collect();
            out.push(values);
            rest = &rest[end..];
        }
        out
    };
    if !xml.contains("<key>Gradient Color Data</key>") {
        return None;
    }
    let mut colors: Vec<Vec<f64>> = arrays("Stops Color")
        .into_iter()
        .filter(|c| c.len() >= 5)
        .collect();
    let mut alphas: Vec<Vec<f64>> = arrays("Stops Alpha")
        .into_iter()
        .filter(|a| a.len() >= 3)
        .collect();
    colors.cold_sort_by(|a, b| a[0].total_cmp(&b[0]));
    alphas.cold_sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mid = |m: f64| m.clamp(MIDPOINT_RANGE.0, MIDPOINT_RANGE.1);
    let gaps = |n: usize| n.saturating_sub(1);
    Some(GradientColors {
        color_mids: colors
            .iter()
            .take(gaps(colors.len()))
            .map(|c| mid(c[1]))
            .collect(),
        alpha_mids: alphas
            .iter()
            .take(gaps(alphas.len()))
            .map(|a| mid(a[1]))
            .collect(),
        colors: colors.iter().map(|c| (c[0], [c[2], c[3], c[4]])).collect(),
        alphas: alphas.iter().map(|a| (a[0], a[2])).collect(),
    })
}

/// One path (`shap`): a header with the closed flag and the bounding box
/// (a fraction of the layer's size `w` × `h`, or pixels), and per vertex three
/// points: the vertex, its out handle, the next vertex's in handle. A project
/// keeps their places in the box (0 to 1; bit 0 of the flags), a preset (.ffx)
/// the points themselves, in pixels: their bounds are the box then (all 269
/// paths of the presets AE 26.2.1 ships with).
fn bezier(shap: &Chunk<'_>, (w, h): (f64, f64)) -> Option<BezierPath> {
    let head = Fields(shap.child(b"shph")?.data);
    let flags = head.u8(3)?;
    let closed = flags & 0x08 == 0;
    let [left, top, right, bottom] = [4, 8, 12, 16].map(|o| head.f32(o).map_or(0.0, f64::from));
    let list = shap.list_child(b"list")?;
    let lhd3 = Fields(list.child(b"lhd3")?.data);
    let (n, size) = (lhd3.u32(8)? as usize, lhd3.u32(16)? as usize);
    let data = list.child(b"ldat").map_or(&[][..], |d| d.data);
    if size != 8 || n % 3 != 0 || data.len() < n * 8 {
        return None;
    }
    let stored = |i: usize| -> [f64; 2] {
        let f = Fields(&data[i * 8..]);
        [0, 4].map(|o| f.f32(o).map_or(0.0, f64::from))
    };
    let bounds = |axis: usize| {
        let all = (0..n).map(|i| stored(i)[axis]);
        all.fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], x| {
            [lo.min(x), hi.max(x)]
        })
    };
    let same = |[lo, hi]: [f64; 2], from: f64, to: f64| {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-3;
        near(lo, from) && near(hi, to)
    };
    let own = flags & 1 == 0 && same(bounds(0), left, right) && same(bounds(1), top, bottom);
    let point = |i: usize| -> [f64; 2] {
        let [u, v] = stored(i);
        if own {
            return [u, v];
        }
        [
            (left + u * (right - left)) * w,
            (top + v * (bottom - top)) * h,
        ]
    };
    let count = n / 3;
    let vertices: Vec<[f64; 2]> = (0..count).map(|i| point(3 * i)).collect();
    let rel = |p: [f64; 2], v: [f64; 2]| [p[0] - v[0], p[1] - v[1]];
    let mut in_tangents = vec![[0.0; 2]; count];
    let mut out_tangents = vec![[0.0; 2]; count];
    for i in 0..count {
        let next = (i + 1) % count;
        out_tangents[i] = rel(point(3 * i + 1), vertices[i]);
        in_tangents[next] = rel(point(3 * i + 2), vertices[next]);
    }
    Some(BezierPath {
        vertices,
        in_tangents,
        out_tangents,
        closed,
        feather: shap
            .child(b"fth5")
            .map_or_else(Vec::new, |f| feather_points(f.data)),
    })
}

/// A mask's variable-width feather points (`fth5`), 32 bytes each: the
/// segment and the interpolation (2: hold) little-endian, then the place on
/// the segment, the radius (negative: "inner", to the left of the path's
/// direction), the corner angle (-1 to 1) and the tension.
fn feather_points(data: &[u8]) -> Vec<bae_model::FeatherPoint> {
    data.as_chunks::<32>()
        .0
        .iter()
        .map(|b| {
            let f = Fields(b);
            let little = |at| f.u32(at).unwrap_or(0).swap_bytes();
            let radius = f.f64(16).unwrap_or(0.0);
            bae_model::FeatherPoint {
                segment: little(0),
                t: f.f64(8).unwrap_or(0.0),
                radius: if radius > -1e-7 {
                    radius.max(0.0)
                } else {
                    -radius
                },
                tension: f.f32(28).unwrap_or(0.0).into(),
                hold: little(4) & 2 != 0,
                inner: radius < 0.0,
                corner_angle: f.f32(24).unwrap_or(0.0).into(),
            }
        })
        .collect()
}

// ---------------------------------------------------------------- effects

/// What a layer's effects are read with.
struct Effects<'r> {
    types: &'r HashMap<String, u8>,
    /// Definitions of the pseudo effects, kept on their instances
    /// (`definition`, JSON): BAE knows them from the file only.
    defs: &'r HashMap<String, bae_model::EffectDef>,
    /// What the parameters AE left out are, by effect ([`pard::unset`]).
    unset: &'r HashMap<String, Vec<(String, pard::Unset)>>,
    layer_path: &'r str,
    /// What point parameters are a fraction of (x of the width, y and z of
    /// the height).
    size: [f64; 3],
    layer_ref: &'r dyn Fn(u32) -> Option<bae_model::PrimPath>,
    /// The layer's mask ids and prim names, for path parameters.
    masks: &'r [(u32, String)],
    clock: &'r Clock,
    layer: &'r LayerInfo,
}

/// An effect parameter's type (the SDK's `PF_ParamType`, from `pard`).
const PARAM_LAYER: u8 = 0;
/// How much of its layer a layer parameter reads: the entry of BAE's menu
/// (Source, Masks, Effects & Masks) and what AE 26.2 keeps (`tdps`).
const STAGES: [(i64, i32); 3] = [(1, 0), (2, -2), (3, -1)];

/// The entry of that menu parameter `id` of effect `mn` starts at: Source, but
/// for the Water Surface of Caustics.
fn first_stage(mn: &str, id: u32) -> i64 {
    match (mn, id) {
        ("APC Caustics", 10) => 3,
        _ => 1,
    }
}
const PARAM_COLOR: u8 = 5;
const PARAM_POINT: u8 = 6;
const PARAM_POINT_3D: u8 = 18;
/// Slider, fixed slider, angle, checkbox, popup, float slider: one number.
const PARAM_SCALARS: &[u8] = &[1, 2, 3, 4, 7, 10];
/// Custom data (Curves, Levels), kept in an `aRbs` after the parameter.
const PARAM_CUSTOM: u8 = 11;
/// A path: one of the layer's masks.
const PARAM_PATH: u8 = 12;
/// No value to read: group markers, buttons, the built-in group.
const PARAM_NO_VALUE: &[u8] = &[9, 13, 14, 15];

/// An effect parameter stream's number and BAE attribute: "<effect
/// matchName>-0007" is parameter 7, "…--9999990" (a plug-in's hidden
/// parameter) -9999990, and numbers of any length. Negative numbers key as
/// their 32 bits, as the plug-in runner keys AE's ids.
fn param_key(mn: &str) -> Option<(i32, String)> {
    let mut named = puppet::PARAMS.iter().chain(&paint::PARAMS);
    if let Some((_, id)) = named.find(|(name, _)| *name == mn) {
        return Some((*id, bae_model::effect::param_attr(*id as u32)));
    }
    let (head, digits) = mn.rsplit_once('-')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = digits.parse().ok()?;
    let id = i32::try_from(if head.ends_with('-') { -n } else { n }).ok()?;
    Some((id, bae_model::effect::param_attr(id as u32)))
}

impl Effects<'_> {
    /// The effect instances in the `ADBE Effect Parade` group, in order.
    fn read(&self, parade: &Chunk<'_>, report: &mut Vec<ReportItem>) -> Vec<PrimTree> {
        let mut out: Vec<PrimTree> = Vec::new();
        let mut current: Option<String> = None;
        let mut engine = 0;
        for c in &parade.children {
            if c.is(b"tdmn") {
                let mn = Fields(c.data).cstr(0, c.data.len());
                current = (mn != "ADBE Group End").then_some(mn);
                engine = 0;
            } else if c.is(b"engv") {
                engine = Fields(c.data).u32(0).unwrap_or(0);
            } else if c.is_list(b"sspc")
                && let Some(mn) = current.take()
            {
                let taken: Vec<String> = out.iter().map(|t| t.name.clone()).collect();
                out.push(self.effect(&mn, c, engine, &taken, report));
            }
        }
        out
    }

    fn effect(
        &self,
        match_name: &str,
        sspc: &Chunk<'_>,
        engine: u32,
        taken: &[String],
        report: &mut Vec<ReportItem>,
    ) -> PrimTree {
        let default_name = sspc
            .child(b"fnam")
            .map(|f| pard::text(f.data))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| match_name.to_owned());
        let group = sspc.list_child(b"tdgp");
        let display = group.and_then(group_name).unwrap_or(default_name);
        let name = unique_name(&sanitize(&display, "effect"), |n| {
            taken.iter().any(|t| t == n)
        });
        let path = format!("{}/effects/{name}", self.layer_path);
        let mut spec = PrimSpec::def(PrimType::EFFECT);
        set(
            &mut spec,
            "match_name",
            Value::String(match_name.to_owned()),
        );
        set(&mut spec, "name", Value::String(display));
        if let Some(json) = self
            .defs
            .get(match_name)
            .and_then(|d| serde_json::to_string(d).ok())
        {
            set(
                &mut spec,
                bae_model::effect::DEFINITION_ATTR,
                Value::String(json),
            );
        }
        // What the plug-in keeps besides its parameters: written back as it is.
        if let Some(state) = sspc.child(b"sdat").filter(|s| !s.data.is_empty()) {
            let state = Value::Bytes(state.data.to_vec().into());
            set(&mut spec, bae_model::effect::STATE_ATTR, state);
        }
        let enabled = group
            .and_then(|g| g.child(b"tdsb"))
            .is_none_or(|sb| Fields(sb.data).u32(0).unwrap_or(1) & 1 != 0);
        set(&mut spec, "enabled", Value::Bool(enabled));
        let mut written = HashSet::new();
        if let Some(g) = group {
            self.params(g, &mut spec, &path, &mut written, report);
        }
        self.fill_unset(match_name, &written, &mut spec);
        shown::show(match_name, &mut spec);
        old_text::read(match_name, &mut spec);
        if match_name == lumetri::EFFECT {
            lumetri::read(&mut spec, &mut |param| {
                unsupported(report, &path, Some(param), NOT_READ_YET);
            });
        }
        let mut children = Vec::new();
        let own = |effect: &str, mn: &str| {
            group
                .filter(|_| match_name == effect)
                .and_then(|g| g.group_item(mn))
        };
        let cx = PropContext {
            clock: self.clock,
            layer: self.layer,
            path: &path,
        };
        if match_name == puppet::EFFECT && engine < 2 {
            puppet::from_before_the_advanced_engine(&mut spec);
        }
        if let Some(arap) = own(puppet::EFFECT, puppet::GROUP) {
            children = puppet::read(arap, &mut spec, self.size, &cx, report);
        }
        if let Some(strokes) = own(paint::EFFECT, paint::GROUP) {
            children = paint::read(strokes, self.size, &cx, self.layer_ref, report);
        }
        PrimTree {
            name,
            spec,
            children,
        }
    }

    /// Parameters of an effect group (and of the parameter groups in it);
    /// `written` gets the matchNames of those the file has a stream for.
    fn params(
        &self,
        group: &Chunk<'_>,
        spec: &mut PrimSpec,
        path: &str,
        written: &mut HashSet<String>,
        report: &mut Vec<ReportItem>,
    ) {
        let mut current: Option<String> = None;
        let mut last: Option<(String, &Chunk<'_>)> = None;
        for c in &group.children {
            if c.is(b"tdmn") {
                let mn = Fields(c.data).cstr(0, c.data.len());
                current = (mn != "ADBE Group End").then_some(mn);
                continue;
            }
            // Custom data follows its parameter's `tdbs`; keyed, one block
            // per key.
            if c.is_list(b"aRbs") {
                if let Some((mn, tdbs)) = &last {
                    let blocks: Vec<&[u8]> = c
                        .children
                        .iter()
                        .filter(|d| d.is(b"aRbp"))
                        .map(|d| d.data)
                        .collect();
                    match self.keyed_custom(mn, tdbs, &blocks, path, report) {
                        Some((key, attr)) => {
                            spec.attrs.insert(key.into(), attr);
                        }
                        None => {
                            if let Some(data) = blocks.first() {
                                self.custom(mn, data, spec, path, report);
                            }
                        }
                    }
                }
                continue;
            }
            let Some(mn) = current.take() else {
                continue;
            };
            if mn == "ADBE Effect Built In Params" {
                self.compositing(c, spec, path, report);
            } else if mn == puppet::GROUP || mn == paint::GROUP {
                // `puppet::read`, `paint::read` have it.
            } else if c.is_list(b"tdgp") {
                self.params(c, spec, path, written, report);
            } else if c.is_list(b"tdbs") {
                self.param(&mn, c, self.types.get(&mn).copied(), spec, path, report);
                written.insert(mn.clone());
                last = Some((mn, c));
            }
        }
    }

    /// Keyed custom data (`tdbs` with keys, a data block per key): Levels'
    /// and Curves' settings, Hue/Saturation's channel ranges, a plug-in's
    /// data, as keys of the values `custom` reads; `None` when not keyed.
    fn keyed_custom(
        &self,
        mn: &str,
        tdbs: &Chunk<'_>,
        blocks: &[&[u8]],
        path: &str,
        report: &mut Vec<ReportItem>,
    ) -> Option<(String, AttrSpec)> {
        raw_prop(tdbs).keys?;
        if matches!(
            mn,
            "ADBE MESH WARP-0004" | "Cryptomatte-0001" | "EXtractoR-0013" | "ADBE Pro Levels2-0002"
        ) {
            return None;
        }
        let key = param_key(mn)?.1;
        let decode = |d: &[u8]| -> Option<Value> {
            match mn {
                "ADBE Easy Levels-0002" if !d.starts_with(&LEVELS_DATA) => {
                    Some(Value::Bytes(d.to_vec().into()))
                }
                "ADBE Easy Levels2-0002" | "ADBE Easy Levels-0002" => {
                    levels(d).map(|b| Value::FloatList(b.into_iter().flatten().collect()))
                }
                "ADBE CurvesCustom-0001" => curve_points(d).map(Value::FloatList),
                liquify::PARAM => liquify::grid(d, [self.size[0], self.size[1]]),
                "ADBE HUE SATURATION-0003" => (d.len() >= 180).then(|| {
                    Value::FloatList(
                        d[..180]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|b| f64::from(i32::from_be_bytes(*b)))
                            .collect(),
                    )
                }),
                _ => Some(Value::Bytes(d.to_vec().into())),
            }
        };
        let values: Vec<Option<Value>> = blocks.iter().map(|d| decode(d)).collect();
        let attr = split_property(tdbs, &values, self.clock, self.layer, path, mn, report)?;
        Some((key, attr))
    }

    /// A parameter's custom data (`aRbp`): Curves' points and Levels'
    /// settings become BAE's parameters; other effects' data is kept as it
    /// is, for the plug-in.
    fn custom(
        &self,
        mn: &str,
        data: &[u8],
        spec: &mut PrimSpec,
        path: &str,
        report: &mut Vec<ReportItem>,
    ) {
        match mn {
            "Cryptomatte-0001" | "EXtractoR-0013" => {
                if let Some(value) = exr_effects::decode(mn, data) {
                    set(
                        spec,
                        if mn == "Cryptomatte-0001" {
                            "param:0001"
                        } else {
                            "param:0013"
                        },
                        value,
                    );
                } else {
                    unsupported(report, path, Some(mn), NOT_READ_YET);
                }
            }
            "ADBE MESH WARP-0004" => match mesh_warp::grid(data) {
                Some(grid) => {
                    set(spec, "param:0004", Value::Bytes(grid.into()));
                    set(spec, mesh_warp::AS_READ, Value::Bytes(data.to_vec().into()));
                }
                None => unsupported(report, path, Some(mn), NOT_READ_YET),
            },
            liquify::PARAM => match liquify::grid(data, [self.size[0], self.size[1]]) {
                Some(_) if liquify::is_still(data) => {}
                Some(mesh) => set(spec, "param:0014", mesh),
                None => unsupported(report, path, Some(mn), NOT_READ_YET),
            },
            "ADBE CurvesCustom-0001" => match curve_points(data) {
                Some(points) if points.is_empty() => {}
                Some(points) => set(spec, "param:0001", Value::FloatList(points)),
                None => unsupported(report, path, Some(mn), NOT_READ_YET),
            },
            // Every channel's settings, as the 25 numbers BAE's Levels keeps
            // (they animate like AE's); the controls are set from them in
            // `shown::show`.
            // (Of the obsolete Levels only what starts as the new one's.)
            "ADBE Easy Levels-0002" if !data.starts_with(&LEVELS_DATA) => {
                set(spec, "param:0002", Value::Bytes(data.to_vec().into()));
            }
            "ADBE Easy Levels2-0002" | "ADBE Easy Levels-0002" => match levels(data) {
                Some(blocks) => set(
                    spec,
                    "param:0002",
                    Value::FloatList(blocks.into_iter().flatten().collect()),
                ),
                None => unsupported(report, path, Some(mn), NOT_READ_YET),
            },
            // Hue/Saturation's Channel Range: AE's 45 big-endian integers, as
            // the numbers BAE keeps.
            "ADBE HUE SATURATION-0003" if data.len() >= 180 => set(
                spec,
                "param:0003",
                Value::FloatList(
                    data[..180]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f64::from(i32::from_be_bytes(*b)))
                        .collect(),
                ),
            ),
            // Levels (Individual Controls) keeps its settings as parameters;
            // the data is only the histogram.
            "ADBE Pro Levels2-0002" => {}
            // Another effect's data (an AE plug-in's, such as Mocha AE's
            // tracks) as the plug-in flattened it, for the plug-in.
            _ => match param_key(mn) {
                Some((_, key)) => set(spec, &key, Value::Bytes(data.to_vec().into())),
                None => unsupported(report, path, Some(mn), NOT_READ_YET),
            },
        }
    }

    fn param(
        &self,
        mn: &str,
        tdbs: &Chunk<'_>,
        ty: Option<u8>,
        spec: &mut PrimSpec,
        path: &str,
        report: &mut Vec<ReportItem>,
    ) {
        // 0 is the effect's own layer.
        let Some((id, key)) = param_key(mn) else {
            unsupported(report, path, Some(mn), NOT_READ_YET);
            return;
        };
        if id == 0 {
            return;
        }
        if ty == Some(PARAM_LAYER)
            && let Some(ae) = tdbs.child(b"tdps").and_then(|c| Fields(c.data).i32(0))
            && let Some((menu, _)) = STAGES.iter().find(|(_, n)| *n == ae)
            && let Some((effect, _)) = mn.rsplit_once('-')
            && *menu != first_stage(effect, id as u32)
        {
            let stage = bae_model::effect::layer_stage_id(id as u32);
            let attr = AttrSpec::with_value(Value::Int(*menu));
            spec.attrs
                .insert(bae_model::effect::param_attr(stage).into(), attr);
        }
        let attr = match ty {
            // None is said where the parameter starts on the effect's own
            // layer: unset, it is that layer.
            Some(PARAM_LAYER) => tdbs
                .child(b"tdpi")
                .and_then(|i| Fields(i.data).u32(0))
                .and_then(|id| (self.layer_ref)(id))
                .map(Value::PrimRef)
                .or_else(|| {
                    self.starts_on_own_layer(mn)
                        .then(|| Value::String(String::new()))
                })
                .map(AttrSpec::with_value),
            Some(t) if PARAM_NO_VALUE.contains(&t) => None,
            Some(t)
                if PARAM_SCALARS.contains(&t)
                    || matches!(t, PARAM_COLOR | PARAM_POINT | PARAM_POINT_3D) =>
            {
                let units = match t {
                    PARAM_COLOR => [1.0 / 255.0; 3],
                    PARAM_POINT | PARAM_POINT_3D => self.size,
                    _ => [1.0; 3],
                };
                let a = raw_prop(tdbs).into_attr(mn, units, self.clock, self.layer, report, path);
                a.map(|a| reshape(a, t))
            }
            // Custom data: read from the `aRbs` after it (`custom`).
            Some(PARAM_CUSTOM) => None,
            // A mask by its id (0: none).
            Some(PARAM_PATH) => {
                let id = tdbs.child(b"tdli").and_then(|t| Fields(t.data).u32(0));
                match id {
                    None | Some(0) => None,
                    Some(id) => {
                        let mask = self
                            .masks
                            .iter()
                            .find(|(i, _)| *i == id)
                            .and_then(|(_, m)| {
                                bae_model::PrimPath::new(&format!("{}/masks/{m}", self.layer_path))
                                    .ok()
                            });
                        if mask.is_none() {
                            unsupported(report, path, Some(mn), NOT_READ_YET);
                        }
                        mask.map(|m| AttrSpec::with_value(Value::PrimRef(m)))
                    }
                }
            }
            // Unknown kinds.
            _ => {
                unsupported(report, path, Some(mn), NOT_READ_YET);
                None
            }
        };
        if let Some(a) = attr {
            spec.attrs.insert(key.into(), a);
        }
    }

    /// Whether layer parameter `mn` starts on the effect's own layer.
    fn starts_on_own_layer(&self, mn: &str) -> bool {
        mn.rsplit_once('-')
            .and_then(|(effect, _)| self.unset.get(effect))
            .is_some_and(|params| {
                params
                    .iter()
                    .any(|(p, unset)| p == mn && *unset == pard::Unset::OwnLayer)
            })
    }

    /// Gives the parameters of effect `match_name` the file has no stream for
    /// (not in `written`) their default, as AE reads them: numbers, colors,
    /// points on this layer, this layer itself, or one of its masks by index
    /// (Stroke's Path: the first; none when the layer has fewer).
    fn fill_unset(&self, match_name: &str, written: &HashSet<String>, spec: &mut PrimSpec) {
        for (mn, unset) in self.unset.get(match_name).into_iter().flatten() {
            if written.contains(mn) {
                continue;
            }
            let Some((_, key)) = param_key(mn) else {
                continue;
            };
            let reference = |path: String| bae_model::PrimPath::new(&path).ok().map(Value::PrimRef);
            let value = match unset {
                pard::Unset::Value(v) => Some(v.clone()),
                pard::Unset::Point(p) => {
                    let at = |i: usize| p.get(i).copied().unwrap_or(0.0) * self.size[i];
                    Some(match p.len() {
                        2 => Value::Vec2([at(0), at(1)]),
                        _ => Value::Vec3([at(0), at(1), at(2)]),
                    })
                }
                pard::Unset::OwnLayer => reference(self.layer_path.to_owned()),
                pard::Unset::Mask(index) => usize::try_from(index - 1)
                    .ok()
                    .and_then(|i| self.masks.get(i))
                    .and_then(|(_, m)| reference(format!("{}/masks/{m}", self.layer_path))),
            };
            if let Some(value) = value {
                spec.attrs.insert(key.into(), AttrSpec::with_value(value));
            }
        }
    }

    /// Compositing Options > Masks (`ADBE Effect Mask Parade`): each
    /// `ADBE Effect Mask` refers to a mask of the layer by its id (`tdli`
    /// of `ADBE Effect Path Stream Ref`, 0: none). The first is kept; AE
    /// combines more, which BAE does not draw yet.
    fn effect_masks(
        &self,
        parade: &Chunk<'_>,
        spec: &mut PrimSpec,
        path: &str,
        report: &mut Vec<ReportItem>,
    ) {
        let mut current: Option<String> = None;
        for c in &parade.children {
            if c.is(b"tdmn") {
                let mn = Fields(c.data).cstr(0, c.data.len());
                current = (mn != "ADBE Group End").then_some(mn);
                continue;
            }
            let Some(mn) = current.take() else {
                continue;
            };
            if mn != "ADBE Effect Mask" || !c.is_list(b"tdgp") {
                continue;
            }
            let id = c
                .group_item("ADBE Effect Path Stream Ref")
                .and_then(|r| r.child(b"tdli"))
                .and_then(|t| Fields(t.data).u32(0))
                .filter(|id| *id != 0);
            let Some(id) = id else {
                continue;
            };
            let mask = self
                .masks
                .iter()
                .find(|(i, _)| *i == id)
                .and_then(|(_, m)| {
                    bae_model::PrimPath::new(&format!("{}/masks/{m}", self.layer_path)).ok()
                });
            match mask {
                Some(mask) if !spec.attrs.contains_key(bae_model::effect::MASK_ATTR) => {
                    spec.attrs.insert(
                        bae_model::effect::MASK_ATTR.to_owned().into(),
                        AttrSpec::with_value(Value::PrimRef(mask)),
                    );
                }
                _ => unsupported(report, path, Some("ADBE Effect Mask"), NOT_READ_YET),
            }
        }
    }

    /// Compositing Options (`ADBE Effect Built In Params`): Effect Opacity
    /// and the GPU switch, stored as shown ([`compositing_attr`]), and the
    /// mask the effect is limited to ([`bae_model::effect::MASK_ATTR`]).
    fn compositing(
        &self,
        group: &Chunk<'_>,
        spec: &mut PrimSpec,
        path: &str,
        report: &mut Vec<ReportItem>,
    ) {
        let mut current: Option<String> = None;
        for c in &group.children {
            if c.is(b"tdmn") {
                let mn = Fields(c.data).cstr(0, c.data.len());
                current = (mn != "ADBE Group End").then_some(mn);
                continue;
            }
            let Some(mn) = current.take() else {
                continue;
            };
            if c.is_list(b"tdbs")
                && matches!(
                    mn.as_str(),
                    "ADBE Effect Mask Opacity" | "ADBE Force CPU GPU"
                )
            {
                let a = raw_prop(c).into_attr(&mn, [1.0; 3], self.clock, self.layer, report, path);
                if let Some(a) = a {
                    spec.attrs.insert(compositing_attr(&mn).into(), a);
                }
            } else if c.is_list(b"tdgp") && mn == "ADBE Effect Mask Parade" {
                self.effect_masks(c, spec, path, report);
            } else if c.list.is_some() {
                // Mask references and anything newer.
                unsupported(report, path, Some(&mn), NOT_READ_YET);
            }
        }
    }
}

mod exr_effects;
mod mesh_warp;
mod old_text;

/// Curves' data: a header, five 256-entry tables (AE's computed curve for
/// RGB, red, green, blue, alpha), then per channel up to 16 points as u16
/// (x, y) in 0–255, the point count and the selected point. BAE's points:
/// (channel, x, y) in 0–1, for the channels that are not straight. The
/// header's last byte is 0 when the pencil drew the curves (AE 26.2): the
/// tables are then the settings, BAE's maps (channel + 5, level, value).
fn curve_points(data: &[u8]) -> Option<Vec<f64>> {
    const POINTS: usize = 4 + 5 * 256;
    const RECORD: usize = 72;
    if data.len() < POINTS + 5 * RECORD {
        return None;
    }
    if data[3] == 0 {
        let tables = data[4..POINTS].as_chunks::<256>().0.iter().enumerate();
        return Some(
            tables
                .flat_map(|(ch, table)| {
                    table.iter().enumerate().flat_map(move |(i, &v)| {
                        [ch as f64 + 5.0, i as f64 / 255.0, f64::from(v) / 255.0]
                    })
                })
                .collect(),
        );
    }
    let mut out = Vec::new();
    for channel in 0..5 {
        let r = Fields(&data[POINTS + channel * RECORD..POINTS + (channel + 1) * RECORD]);
        let count = r.u32(64)? as usize;
        if !(2..=16).contains(&count) {
            return None;
        }
        let points: Vec<[f64; 2]> = (0..count)
            .map(|i| {
                let v = |o: usize| f64::from(r.u16(i * 4 + o).unwrap_or(0)) / 255.0;
                [v(0), v(2)]
            })
            .collect();
        if points == [[0.0, 0.0], [1.0, 1.0]] {
            continue;
        }
        for [x, y] in points {
            out.extend([channel as f64, x, y]);
        }
    }
    Some(out)
}

/// What Levels' data starts with.
const LEVELS_DATA: [u8; 4] = [0, 0x0f, 0x10, 0xa7];

/// Levels' data: a header, then per channel (RGB, red, green, blue, alpha)
/// input black, input white, gamma, output black, output white (f32).
fn levels(data: &[u8]) -> Option<Vec<[f64; 5]>> {
    if data.len() < 8 + 5 * 20 {
        return None;
    }
    let f = Fields(data);
    Some(
        (0..5)
            .map(|c| std::array::from_fn(|i| f.f32(8 + c * 20 + i * 4).map_or(0.0, f64::from)))
            .collect(),
    )
}

/// Effect values in the interchange's types: 2D points are `vec2`, colors
/// RGBA (the file keeps ARGB).
fn reshape(mut a: AttrSpec, ty: u8) -> AttrSpec {
    let fix = |v: &mut Value| match (ty, &*v) {
        (PARAM_POINT, Value::Vec3(p)) => *v = Value::Vec2([p[0], p[1]]),
        (PARAM_COLOR, Value::FloatList(c)) if c.len() == 4 => {
            *v = Value::Color([c[1], c[2], c[3], c[0]]);
        }
        _ => {}
    };
    if let Some(v) = a.value.as_mut() {
        fix(v);
    }
    for k in a.keyframes.values_mut() {
        fix(&mut k.value);
    }
    a
}

/// A report line about something the reader does not read yet.
fn unsupported(report: &mut Vec<ReportItem>, path: &str, what: Option<&str>, message: &str) {
    report.push(ReportItem {
        code: "aep_not_read".into(),
        path: Some(path.to_owned()),
        attr: None,
        match_name: what.map(str::to_owned),
        message: Some(message.to_owned()),
    });
}

/// What was not read of a comp or a layer, by name, one a line: it is in the
/// `.aep` alone. Said before the project is saved as something else.
pub const UNREAD: &str = "ae:unread";

const LETTERS_KEPT: &str =
    "characters that turn towards the camera, each by itself: kept, not drawn so";

/// Notes on each of `comps` and its layers what `report` says was not read.
fn keep_unread(comps: &mut [PrimTree], report: &[ReportItem]) {
    // (Of these nothing is lost.)
    let lost = |i: &&ReportItem| {
        let said = i.message.as_deref();
        said != Some(LETTERS_KEPT) && said != Some(puppet::ON_NO_MESH)
    };
    for item in report.iter().filter(lost) {
        let Some(path) = item.path.as_deref().and_then(|p| p.strip_prefix("/comps/")) else {
            continue;
        };
        let mut names = path.split('/');
        let comp = names.next();
        let Some(mut on) = comps.iter_mut().find(|c| Some(&*c.name) == comp) else {
            continue;
        };
        if names.next() == Some("layers") {
            let layer = names.next();
            let layers = on.children.iter().position(|c| c.name == "layers");
            let at = layers.and_then(|l| {
                let layers = &on.children[l].children;
                Some((l, layers.iter().position(|t| Some(&*t.name) == layer)?))
            });
            if let Some((l, i)) = at {
                on = &mut on.children[l].children[i];
            }
        }
        // The effect, mask or shape in the layer, and its property.
        let (mut inside, mut words) = (&*on, Vec::new());
        for name in names {
            let Some(next) = inside.children.iter().find(|c| c.name == name) else {
                break;
            };
            inside = next;
            let named = next.spec.attrs.get("name").and_then(|a| a.value.as_ref());
            words.extend(named.and_then(Value::as_str));
        }
        words.extend(item.match_name.as_deref());
        let line = words.join(" › ");
        let had = on.spec.attrs.get(UNREAD).and_then(|a| a.value.as_ref());
        let had = had.and_then(Value::as_str).unwrap_or_default();
        if !line.is_empty() && !had.lines().any(|l| l == line) {
            let all = [had, &line].join(if had.is_empty() { "" } else { "\n" });
            set(&mut on.spec, UNREAD, Value::String(all));
        }
    }
}

/// AE's value for a Transform property the file leaves out.
fn default_transform(
    mn: &str,
    info: &LayerInfo,
    source: Option<&Item<'_>>,
    comp: (u32, u32),
    zoom: Option<f64>,
) -> Option<Value> {
    let center = |(w, h): (u32, u32)| Value::Vec3([f64::from(w) / 2.0, f64::from(h) / 2.0, 0.0]);
    // A camera: `zoom` in front of the comp's centre, aimed at it (its Point
    // of Interest is where other layers keep the anchor point).
    if let Some(zoom) = zoom {
        let (w, h) = (f64::from(comp.0), f64::from(comp.1));
        match mn {
            "ADBE Position" => return Some(Value::Vec3([w / 2.0, h / 2.0, -zoom])),
            "ADBE Position_2" => return Some(Value::Float(-zoom)),
            "ADBE Anchor Point" => return Some(center(comp)),
            _ => {}
        }
    }
    Some(match mn {
        "ADBE Anchor Point" => match (info.kind, source) {
            ("solid" | "adjustment" | "footage" | "pre_comp", Some(src)) => {
                let size = src
                    .footage
                    .as_ref()
                    .map(|f| (f.width, f.height))
                    .or(src.size)
                    .unwrap_or((0, 0));
                center(size)
            }
            // A null's default is its corner, unlike its solid's.
            _ => Value::Vec3([0.0; 3]),
        },
        "ADBE Position" => center(comp),
        "ADBE Position_0" => Value::Float(f64::from(comp.0) / 2.0),
        "ADBE Position_1" => Value::Float(f64::from(comp.1) / 2.0),
        "ADBE Position_2" => Value::Float(0.0),
        "ADBE Scale" => Value::Vec3([100.0; 3]),
        "ADBE Orientation" => Value::Vec3([0.0; 3]),
        "ADBE Rotate X" | "ADBE Rotate Y" | "ADBE Rotate Z" => Value::Float(0.0),
        "ADBE Opacity" => Value::Float(if info.kind == "null" { 0.0 } else { 100.0 }),
        _ => return None,
    })
}

/// A comp's frame: its size in pixels and their aspect ratio.
#[derive(Clone, Copy)]
struct CompFrame {
    size: (u32, u32),
    pixel_aspect: f64,
}

impl CompFrame {
    /// AE's camera zoom for the comp: a 50 mm lens on 36 mm film across
    /// its width in square pixels.
    fn default_zoom(self) -> f64 {
        default_zoom(self.size.0, self.pixel_aspect)
    }
}

/// A new camera's zoom (and focus distance) in AE: a 50 mm lens on 36 mm
/// film across the comp's width.
pub(crate) fn default_zoom(width: u32, pixel_aspect: f64) -> f64 {
    f64::from(width) * pixel_aspect * 50.0 / 36.0
}

/// A new camera's aperture in AE 26.2.1 (pixels), whatever the comp.
pub(crate) const DEFAULT_APERTURE: f64 = 25.309_336_332_958_4;

/// A comp's clock: ticks per second and AE's (decimal) frame rate.
#[derive(Clone, Copy)]
struct Clock {
    base: f64,
    /// The frame rate whose frames times snap to; infinite: they do not.
    fps: f64,
}

impl Clock {
    /// `seconds` on an AE frame when it is within 1/100 frame of one (AE
    /// stores some times a few ticks off, e.g. on reversed layers).
    fn snap(&self, seconds: f64) -> f64 {
        let f = seconds * self.fps;
        let n = f.round();
        if (f - n).abs() < 0.01 {
            n / self.fps
        } else {
            seconds
        }
    }
}

fn reduce(num: u32, den: u32) -> FrameRate {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let g = gcd(num, den).max(1);
    FrameRate::new(num / g, den / g)
}

#[derive(Debug, Default, Clone, Copy)]
struct LayerFlags {
    /// Auto-Orient: along the path, or towards the camera (cameras and
    /// lights: their point of interest).
    along_path: bool,
    towards: bool,
    enabled: bool,
    audio: bool,
    effects: bool,
    motion_blur: bool,
    locked: bool,
    shy: bool,
    collapse: bool,
    solo: bool,
    three_d: bool,
    /// A text layer's Per-character 3D.
    per_char_3d: bool,
    adjustment: bool,
    /// Preserve Underlying Transparency.
    preserve: bool,
    /// Sampling: Bicubic (else Bilinear).
    bicubic: bool,
    /// Frame blending on; by Pixel Motion (else Frame Mix).
    frame_blend: bool,
    pixel_motion: bool,
    environment: bool,
    null: bool,
    guide: bool,
}

/// The layer header (`ldta`) and name.
#[derive(Debug)]
struct LayerInfo {
    id: u32,
    name: String,
    kind: &'static str,
    source: Option<u32>,
    parent: Option<u32>,
    matte_layer: Option<u32>,
    /// The header has no matte layer at all (AE before 2023, where a
    /// layer's track matte is the layer above it).
    matte_above: bool,
    /// Comp time of layer time 0, seconds.
    start: f64,
    /// In and out points in layer time, seconds.
    in_point: f64,
    out_point: f64,
    stretch: f64,
    flags: LayerFlags,
    blend: u8,
    dancing: bool,
    matte: u8,
    quality: u16,
    label: u8,
    /// Lights: parallel, spot, point, ambient; a mesh layer's shape
    /// (`mesh::SHAPES`).
    light: u8,
    /// Auto-Orient ▸ Orient Each Character Independently.
    towards_letters: bool,
    /// It has a name of its own, which is its source's.
    named: bool,
}

impl LayerInfo {
    fn read(list: &Chunk<'_>, reader: &Reader<'_>) -> Self {
        let f = Fields(list.child(b"ldta").map_or(&[][..], |c| c.data));
        let flags = LayerFlags {
            along_path: f.bit(38, 0),
            towards: f.bit(38, 5) || f.bit(38, 6) || write::light_not_aimed(f.0),
            guide: f.bit(37, 1),
            null: f.bit(38, 7),
            solo: f.bit(38, 3),
            three_d: f.bit(38, 2),
            per_char_3d: f.bit(37, 3),
            adjustment: f.bit(38, 1),
            enabled: f.bit(39, 0),
            audio: f.bit(39, 1),
            effects: f.bit(39, 2),
            motion_blur: f.bit(39, 3),
            locked: f.bit(39, 5),
            shy: f.bit(39, 6),
            collapse: f.bit(39, 7),
            preserve: f.bit(103, 0),
            bicubic: f.bit(37, 6),
            frame_blend: f.bit(39, 4),
            pixel_motion: f.bit(37, 2),
            environment: f.bit(37, 5),
        };
        let source = f.u32(40).filter(|s| *s != 0 && *s != u32::MAX);
        let src = source.and_then(|s| reader.item(s));
        let kind = match f.u8(131).unwrap_or(0) {
            1 => "light",
            2 => "camera",
            3 => "text",
            4 => "shape",
            7 => "mesh",
            _ if flags.null => "null",
            _ => match src {
                Some(s) if s.kind == ItemKind::Comp => "pre_comp",
                Some(s) if s.footage.as_ref().is_some_and(|f| f.solid.is_some()) => {
                    if flags.adjustment {
                        "adjustment"
                    } else {
                        "solid"
                    }
                }
                // A sound file (no pictures) makes an audio layer.
                Some(s) if s.footage.as_ref().is_some_and(|f| f.audio && f.width == 0) => "audio",
                Some(_) => "footage",
                None => "null",
            },
        };
        let mut name = list.utf8().unwrap_or_default();
        let named = !name.is_empty() && src.is_some_and(|s| s.name == name);
        if name.is_empty() {
            name = src
                .map(|s| s.name.clone())
                .unwrap_or_else(|| f.cstr(64, 32));
        }
        let divisor = f.u32(108).filter(|d| *d != 0).unwrap_or(1);
        let stretch = f64::from(f.i32(8).unwrap_or(1)) * 100.0 / f64::from(divisor);
        LayerInfo {
            id: f.u32(0).unwrap_or(0),
            name,
            kind,
            source,
            parent: f.u32(132).filter(|p| *p != 0),
            matte_layer: f.u32(160).filter(|p| *p != 0),
            matte_above: f.u32(160).is_none(),
            start: f.ratio(12, 16).unwrap_or(0.0),
            in_point: f.ratio(20, 24).unwrap_or(0.0),
            out_point: f.ratio(28, 32).unwrap_or(0.0),
            stretch: if stretch == 0.0 { 100.0 } else { stretch },
            flags,
            blend: f.u8(99).unwrap_or(2),
            dancing: f.bit(103, 1),
            matte: f.u8(107).unwrap_or(0),
            quality: f.u16(4).unwrap_or(2),
            label: f.u8(61).unwrap_or(0),
            light: f.u8(139).unwrap_or(0),
            towards_letters: f.bit(37, 4),
            named,
        }
    }
}

// ---------------------------------------------------------------- properties

/// What a layer's property tree holds (the parts read so far).
#[derive(Default)]
struct Props<'a> {
    /// Transform properties by matchName.
    transform: HashMap<String, RawProp<'a>>,
    /// Position's dimensions are separated.
    separated: bool,
}

/// One property as stored: its info, static value and keyframe list.
struct RawProp<'a> {
    tdb4: Option<&'a [u8]>,
    cdat: Option<&'a [u8]>,
    keys: Option<(&'a [u8], &'a [u8])>,
    /// Orientation keys' values (`otda`, three doubles each).
    orientation: Vec<&'a [u8]>,
    expression: Option<Expression>,
    /// Constrain Proportions off ([`unlinked`]).
    unlinked: bool,
}

/// The layer's Transform properties (from its root property group).
fn transform_props<'a>(root: &'a Chunk<'a>) -> Props<'a> {
    let mut props = Props::default();
    let Some(group) = root.group_item("ADBE Transform Group") else {
        return props;
    };
    for (mn, c) in items(group) {
        if !(c.is_list(b"tdbs") || c.is_list(b"otst")) {
            continue;
        }
        if mn == "ADBE Position"
            && let Some(sb) = c
                .child(b"tdsb")
                .or_else(|| c.list_child(b"tdbs").and_then(|t| t.child(b"tdsb")))
        {
            props.separated = Fields(sb.data).u32(0).unwrap_or(0) & 0x800 != 0;
        }
        props.transform.insert(mn, raw_prop(c));
    }
    props
}

fn raw_prop<'a>(c: &'a Chunk<'a>) -> RawProp<'a> {
    // `otst` (orientation) wraps the property in a `tdbs` and keeps the key
    // values in `otky`.
    let tdbs = if c.is_list(b"otst") {
        c.list_child(b"tdbs").unwrap_or(c)
    } else {
        c
    };
    let keys = tdbs.list_child(b"list").and_then(|l| {
        Some((
            l.child(b"lhd3")?.data,
            l.child(b"ldat").map_or(&[][..], |d| d.data),
        ))
    });
    let orientation = c
        .list_child(b"otky")
        .map(|o| {
            o.children
                .iter()
                .filter(|k| k.is(b"otda"))
                .map(|k| k.data)
                .collect()
        })
        .unwrap_or_default();
    let tdb4 = tdbs.child(b"tdb4").map(|t| t.data);
    let expression = tdbs
        .children
        .iter()
        .filter(|k| k.is(b"Utf8"))
        .map(|k| String::from_utf8_lossy(k.data))
        .find(|s| !s.is_empty() && s != "-_0_/-")
        .map(std::borrow::Cow::into_owned)
        // Older files: a NUL-terminated string.
        .or_else(|| {
            let e = tdbs.child(b"expr")?.data;
            let e = &e[..e.iter().position(|b| *b == 0).unwrap_or(e.len())];
            (!e.is_empty()).then(|| match std::str::from_utf8(e) {
                Ok(text) => text.to_owned(),
                Err(_) => e.iter().map(|b| char::from(*b)).collect(),
            })
        })
        .map(|source| Expression {
            source,
            // The switch beside it in the Timeline.
            enabled: tdb4.is_none_or(|t| t.get(119) != Some(&1)),
        });
    RawProp {
        tdb4,
        cdat: tdbs.child(b"cdat").map(|t| t.data),
        keys,
        orientation,
        expression,
        unlinked: unlinked(tdbs),
    }
}

impl RawProp<'_> {
    /// The clock of the property's keys: `comp`'s with the ticks per second
    /// they are stored in. AE gives a property another time base than its
    /// comp's when its layer is stretched after it was animated (150 %: 3/2
    /// of the comp's, so the keys stay whole numbers).
    fn clock(&self, comp: &Clock) -> Clock {
        let base = self
            .tdb4
            .and_then(|t| Fields(t).u32(12))
            .filter(|b| *b > 0)
            .map_or(comp.base, f64::from);
        Clock { base, ..*comp }
    }

    /// Dimensions of the value (from `tdb4`, else from `cdat`).
    fn dims(&self) -> usize {
        self.tdb4
            .and_then(|t| Fields(t).u16(2))
            .map(usize::from)
            .filter(|d| (1..=4).contains(d))
            .unwrap_or(1)
    }

    fn spatial(&self, mn: &str) -> bool {
        matches!(
            mn,
            "ADBE Anchor Point" | "ADBE Position" | "ADBE Point of Interest"
        ) || self
            .tdb4
            .and_then(|t| Fields(t).u8(5))
            .is_some_and(|b| b & 0x08 != 0)
    }

    fn into_attr(
        self,
        mn: &str,
        units: [f64; 3],
        clock: &Clock,
        layer: &LayerInfo,
        report: &mut Vec<ReportItem>,
        layer_path: &str,
    ) -> Option<AttrSpec> {
        // AE keeps a point's speed as a fraction of the height, whatever its
        // direction (AE 26.2.1).
        let scale = units[usize::from(self.spatial(mn))];
        let dims = if mn == "ADBE Orientation" {
            3
        } else {
            self.dims()
        };
        let value_of = |v: &[f64]| -> Value {
            let v: Vec<f64> = v
                .iter()
                .enumerate()
                .map(|(i, x)| x * units[i.min(2)])
                .collect();
            match (mn, v.len()) {
                (_, 1) => Value::Float(v[0]),
                // Positions, anchors and scales are 3D in the scripting API.
                (_, 2) => Value::Vec3([v[0], v[1], if mn == "ADBE Scale" { 100.0 } else { 0.0 }]),
                (_, 3) => Value::Vec3([v[0], v[1], v[2]]),
                _ => Value::FloatList(v),
            }
        };
        let mut spec = AttrSpec {
            expression: self.expression.clone(),
            ..Default::default()
        };
        let count = self
            .keys
            .map_or(0, |(h, _)| Fields(h).u32(8).unwrap_or(0) as usize);
        if count == 0 {
            let v = if mn == "ADBE Orientation" {
                let o = self.orientation.first().map(|d| Fields(d));
                o.map(|o| {
                    (0..3)
                        .map(|i| o.f64(i * 8).unwrap_or(0.0))
                        .collect::<Vec<_>>()
                })
                .or_else(|| self.cdat.map(|c| doubles(c, 3)))?
            } else {
                doubles(self.cdat?, dims)
            };
            spec.value = Some(value_of(&v));
            return Some(spec);
        }
        let (header, data) = self.keys?;
        let clock = &self.clock(clock);
        let size = Fields(header).u32(16).unwrap_or(0) as usize;
        // Keys share one ease (spatial properties, colors) or have one per
        // dimension; the size tells them apart except at three dimensions,
        // where the spatial flag does.
        let spatial = self.spatial(mn);
        let shared = spatial || (size != 8 + 40 * dims && size == 56 + 24 * dims);
        if size == 0 || data.len() < size * count {
            unsupported(
                report,
                layer_path,
                Some(mn),
                "keyframes stored in a way BAE cannot read yet",
            );
            return None;
        }
        for k in 0..count {
            let item = Fields(&data[k * size..(k + 1) * size]);
            let ticks = item.i32(0).unwrap_or(0);
            let (interp_in, interp_out, mut flags, label) = key_header(&item);
            let ease = |side: Interpolation, speed: f64, influence: f64| {
                let mut ease = ease(speed, influence, scale);
                // (A side made Bezier by a script, never eased: AE 26.2.1 says 0 % and
                // draws that.)
                if side == Interpolation::Bezier && influence == 0.0 {
                    ease.influence = 0.0;
                }
                ease
            };
            let (value, ease_in, ease_out, spatial_in, spatial_out) = if mn == "ADBE Orientation" {
                let v = self
                    .orientation
                    .get(k)
                    .map(|d| doubles(d, 3))
                    .unwrap_or_else(|| vec![0.0; 3]);
                let e = |o: usize| item.f64(o).unwrap_or(0.0);
                (
                    v,
                    // (As in a point's key: at 16 is something else, here how many seconds
                    // of the layer it is to the next one.)
                    vec![ease(interp_in, e(24), e(32))],
                    vec![ease(interp_out, e(40), e(48))],
                    None,
                    None,
                )
            } else if shared {
                let n = (size.saturating_sub(56) / 24).clamp(1, 4);
                let at = |i: usize| item.f64(16 + i * 8).unwrap_or(0.0);
                flags.spatial_continuous = item.bit(11, 0);
                flags.spatial_auto_bezier = item.bit(11, 1);
                let v: Vec<f64> = (0..n).map(|i| at(5 + i)).collect();
                let tan = |o: usize| {
                    let t: Vec<f64> = (0..n.min(3)).map(|i| at(5 + o + i) * units[i]).collect();
                    [
                        t[0],
                        t.get(1).copied().unwrap_or(0.0),
                        t.get(2).copied().unwrap_or(0.0),
                    ]
                };
                (
                    v,
                    vec![ease(interp_in, at(1), at(2))],
                    vec![ease(interp_out, at(3), at(4))],
                    spatial.then(|| tan(n)),
                    spatial.then(|| tan(2 * n)),
                )
            } else {
                let n = dims;
                let at = |i: usize| item.f64(8 + i * 8).unwrap_or(0.0);
                let v: Vec<f64> = (0..n).map(at).collect();
                let eases = |side: Interpolation, o: usize| -> Vec<Ease> {
                    (0..n)
                        .map(|i| ease(side, at(o * n + i), at((o + 1) * n + i)))
                        .collect()
                };
                (v, eases(interp_in, 1), eases(interp_out, 3), None, None)
            };
            spec.keyframes.insert(
                key_time(ticks, flags.roving, clock, layer),
                Keyframe {
                    value: value_of(&value),
                    interp_in,
                    interp_out,
                    ease_in,
                    ease_out,
                    spatial_in,
                    spatial_out,
                    flags,
                    label,
                },
            );
        }
        Some(spec)
    }
}

/// A key's interpolation in and out, its flags and its label (bytes 4–7).
fn key_header(item: &Fields<'_>) -> (Interpolation, Interpolation, KeyframeFlags, u8) {
    let interp = |b: Option<u8>| match b {
        Some(2) => Interpolation::Bezier,
        Some(3) => Interpolation::Hold,
        _ => Interpolation::Linear,
    };
    let flags16 = item.u16(6).unwrap_or(0);
    let flags = KeyframeFlags {
        temporal_continuous: flags16 & (1 << 3) != 0,
        temporal_auto_bezier: flags16 & (1 << 4) != 0,
        roving: flags16 & (1 << 5) != 0,
        ..Default::default()
    };
    (
        interp(item.u8(4)),
        interp(item.u8(5)),
        flags,
        ((flags16 >> 6) & 0x1F) as u8,
    )
}

/// A temporal ease: the speed in the property's units, the influence a
/// fraction (0 when never set, where AE reports 16.67 %). AE stores NaN as the
/// speed into the first keyframe of a layer made 3D, and reports 0.
fn ease(speed: f64, influence: f64, scale: f64) -> Ease {
    Ease {
        speed: if speed.is_finite() {
            speed * scale
        } else {
            0.0
        },
        influence: if influence > 0.0 {
            influence * 100.0
        } else {
            100.0 / 6.0
        },
    }
}

/// A key's time: ticks in layer time to comp time, on a frame unless the
/// key roves (AE spaces roving keys freely).
fn key_time(ticks: i32, roving: bool, clock: &Clock, layer: &LayerInfo) -> Time {
    let layer_seconds = f64::from(ticks) / clock.base;
    let comp_seconds = layer.start + layer_seconds * layer.stretch / 100.0;
    let comp_seconds = if roving {
        comp_seconds
    } else {
        clock.snap(comp_seconds)
    };
    Time((comp_seconds * Time::FLICKS_PER_SECOND as f64).round() as i64)
}

/// `n` big-endian doubles (missing ones are 0).
fn doubles(data: &[u8], n: usize) -> Vec<f64> {
    let f = Fields(data);
    (0..n).map(|i| f.f64(i * 8).unwrap_or(0.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_streams_of_any_number_key_like_plugin_ids() {
        assert_eq!(param_key("ADBE Glo2-0007"), Some((7, "param:0007".into())));
        assert_eq!(
            param_key("PEDG2-12345"),
            Some((12345, "param:12345".into()))
        );
        assert_eq!(
            param_key("Unmult--9999990"),
            Some((-9_999_990, format!("param:{}", -9_999_990i32 as u32)))
        );
        assert_eq!(param_key("ADBE Glo2-0000"), Some((0, "param:0000".into())));
        assert_eq!(param_key("ADBE Group End"), None);
    }

    /// The first keyframe of a layer made 3D: NaN in the file, 0 in AE.
    #[test]
    fn a_speed_that_is_no_number_is_none() {
        let e = ease(f64::NAN, 0.25, 2.0);
        assert_eq!((e.speed, e.influence), (0.0, 25.0));
        assert_eq!(ease(3.0, 0.25, 2.0).speed, 6.0);
    }

    /// AE 26.2 projects (32 bpc, sRGB, linearized / 1.0-gamma blending).
    #[test]
    fn project_color_settings() {
        let chunk = |id: &[u8; 4], data: &'static [u8]| Chunk {
            id: *id,
            list: None,
            data,
            children: Vec::new(),
        };
        let mut nnhd = [0u8; 40];
        nnhd[24] = 2;
        let nnhd: &'static [u8] = Box::leak(Box::new(nnhd));
        let srgb =
            br#"{"baseColorProfile":{"colorProfileName":"sRGB IEC61966-2.1"},"baseProfileType":2}"#;
        let root = [
            chunk(b"nnhd", nnhd),
            chunk(b"lnrp", &[1]),
            chunk(b"PwCs", &[1]),
            chunk(b"Utf8", srgb),
            chunk(b"pdvc", &[1]),
            chunk(b"Utf8", b"{}"),
        ];
        let spec = project_settings(&root);
        let get = |a: &str| spec.attrs.get(a).and_then(|s| s.value.clone());
        assert_eq!(get("bit_depth"), Some(Value::Enum("32".into())));
        assert_eq!(
            get("working_space"),
            Some(Value::String("sRGB IEC61966-2.1".into()))
        );
        assert_eq!(get("linearize"), Some(Value::Bool(true)));
        assert_eq!(get("blend_colors_using_gamma_1"), None);
        // Working space None, linear blending.
        let none = [
            chunk(b"lnrb", &[1]),
            chunk(b"PwCs", &[1]),
            chunk(b"Utf8", b"{}"),
        ];
        let spec = project_settings(&none);
        assert_eq!(spec.attrs.get("working_space"), None);
        assert_eq!(
            spec.attrs
                .get("blend_colors_using_gamma_1")
                .and_then(|s| s.value.clone()),
            Some(Value::Bool(true))
        );
    }

    /// Every Curves block in T11 (AE's own presets): each point lies on the
    /// curve AE computed and stored next to it.
    #[test]
    fn pencil_curves_read_as_maps() {
        // AE 26.2's data after the pencil: header 00 01 00 00, the maps.
        let mut data = vec![0, 1, 0, 0];
        for ch in 0..5u8 {
            data.extend((0..=255u8).map(|i| if ch == 1 { 255 - i } else { i }));
        }
        data.extend([0; 5 * 72]);
        let flat = curve_points(&data).unwrap();
        assert_eq!(flat.len(), 5 * 256 * 3);
        // Red (channel 6) inverted.
        assert_eq!(&flat[256 * 3..256 * 3 + 3], &[6.0, 0.0, 1.0]);
    }

    #[test]
    fn curve_points_lie_on_aes_own_curve() {
        use std::io::Read as _;
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/aep/t11.aep.gz");
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
            .read_to_end(&mut bytes)
            .unwrap();
        fn blobs<'a>(chunks: &'a [Chunk<'a>], out: &mut Vec<&'a [u8]>) {
            for c in chunks {
                if c.is(b"aRbp") && c.data.len() == 1644 {
                    out.push(c.data);
                }
                blobs(&c.children, out);
            }
        }
        // The RIFX body (AE appends XMP metadata after it).
        let len = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let root = parse_chunks(&bytes[12..8 + len], 0).unwrap();
        let mut found = Vec::new();
        blobs(&root, &mut found);
        let mut points = 0;
        for data in &found {
            let flat = curve_points(data).unwrap();
            for p in flat.as_chunks::<3>().0 {
                let (ch, x, y) = (p[0] as usize, p[1] * 255.0, p[2] * 255.0);
                let table = data[4 + ch * 256 + x.round() as usize];
                assert!((f64::from(table) - y).abs() <= 1.0, "{p:?} vs {table}");
                points += 1;
            }
        }
        assert!(
            found.len() >= 3 && points >= 9,
            "{} blocks, {points} points",
            found.len()
        );
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(read_aep(b"", "x").is_err());
        assert!(read_aep(b"RIFX\0\0\0\x10Egg!LIST\xff\xff\xff\xff", "x").is_err());
        // A valid header with no project folder.
        assert!(read_aep(b"RIFX\0\0\0\x04Egg!", "x").is_err());
        let mut fuzz = b"RIFX\0\0\0\x20Egg!LIST\0\0\0\x14FoldLIST\0\0\0\x08Item".to_vec();
        fuzz.extend_from_slice(&[0; 8]);
        assert!(read_aep(&fuzz, "x").is_ok());
    }

    /// An unnamed footage item is called by its file name, also when the
    /// project was saved on Windows (its colour bars show only that, AE 26.0).
    #[test]
    fn footage_is_named_by_its_file_name_on_every_platform() {
        let mut sspc = vec![0; 62];
        sspc[22..26].copy_from_slice(b"MooV");
        sspc[30..34].copy_from_slice(&3840u32.to_be_bytes());
        sspc[34..38].copy_from_slice(&2160u32.to_be_bytes());
        let leaf = |id: &[u8; 4], data| Chunk {
            id: *id,
            list: None,
            data,
            children: Vec::new(),
        };
        let list = |ty: &[u8; 4], children| Chunk {
            id: *b"LIST",
            list: Some(*ty),
            data: &[],
            children,
        };
        for (path, name) in [
            (
                r#"{"fullpath":"\\\\NAS-01\\项目素材\\2026\\镜头\\A001_C002_拍摄素材_final.mov"}"#,
                "A001_C002_拍摄素材_final.mov",
            ),
            (r#"{"fullpath":"D:\\footage\\clip 1.mov"}"#, "clip 1.mov"),
            (
                r#"{"fullpath":"/Volumes/footage/clip 2.mov"}"#,
                "clip 2.mov",
            ),
        ] {
            let item = list(
                b"Item",
                vec![list(
                    b"Pin ",
                    vec![
                        leaf(b"sspc", &sspc),
                        list(b"Als2", vec![leaf(b"alas", path.as_bytes())]),
                    ],
                )],
            );
            let f = footage(&item).unwrap();
            assert_eq!((f.width, f.height), (3840, 2160));
            assert_eq!(footage_name(&item, &f), name);
        }
    }

    #[test]
    fn folder_alias_names_the_first_sequence_frame_even_when_offline() {
        let leaf = |id, data| Chunk {
            id,
            data,
            list: None,
            children: vec![],
        };
        let alias = br#"{"fullpath":"\\\\server\\share\\seq","target_is_folder":true}"#;
        for (prefix, first, digits, filename, pattern) in [
            ("图_", 47_u32, 3_u32, "图_047.jpg", "图_###.jpg"),
            ("", 0, 1, "0.jpg", "#.jpg"),
            ("take-", 1234, 6, "take-001234.jpg", "take-######.jpg"),
        ] {
            // Fields and direct Utf8 chunks observed in AE 26 PNG, JPEG and TIFF sequences.
            let mut fields = [0; 222];
            fields[172..176].copy_from_slice(&first.to_be_bytes());
            fields[180..184].copy_from_slice(&digits.to_be_bytes());
            fields[186] = u8::from(!prefix.is_empty());
            fields[187] = 1;
            // A part of the sequence only.
            fields[185] = u8::from(first == 47);
            let mut pin = Chunk {
                id: *b"LIST",
                list: Some(*b"Pin "),
                data: &[],
                children: vec![Chunk {
                    id: *b"LIST",
                    list: Some(*b"Als2"),
                    data: &[],
                    children: vec![leaf(*b"alas", alias)],
                }],
            };
            if !prefix.is_empty() {
                pin.children.push(leaf(*b"Utf8", prefix.as_bytes()));
            }
            pin.children.push(leaf(*b"Utf8", b".jpg"));
            let source = footage_file(&pin, &Fields(&fields)).unwrap();
            assert_eq!(source.path, format!(r"\\server\share\seq\{filename}"));
            assert_eq!(source.sequence, Some((first, pattern.to_owned())));
            assert_eq!(source.part, first == 47);
        }
    }

    #[test]
    fn blend_modes_are_tokens_bae_knows() {
        for (_, t) in BLEND_MODES {
            assert!(bae_model::schema::BLEND_MODES.contains(t), "{t}");
        }
    }
}

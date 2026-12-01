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
//! tangents, roving, labels), and effects (instances, names, switches,
//! parameter values and keyframes, layer parameters, expressions). What is
//! not read yet (masks, shape contents, text, markers, custom effect data…)
//! is listed in the report, never guessed.

use std::collections::HashMap;

use bae_model::{
    AttrSpec, Ease, Expression, FrameRate, Interpolation, Keyframe, KeyframeFlags, PrimSpec,
    PrimTree, PrimType, Specifier, Time, Value,
};

use crate::Error;
use crate::format::{Generator, Interchange, ReportItem, Source};
use crate::import::{sanitize, unique_name};
use crate::names;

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
    "ADBE Point of Interest",
];

/// Groups of a layer that are not read yet, by matchName, for the report.
const NOT_READ: &[&str] = &[
    "ADBE Mask Parade",
    "ADBE Root Vectors Group",
    "ADBE Text Properties",
    "ADBE Camera Options Group",
    "ADBE Light Options Group",
    "ADBE Marker",
    "ADBE Time Remapping",
];

/// The report's words for a group in [`NOT_READ`] (translated by the UI).
const NOT_READ_YET: &str =
    "not read from .aep files yet: export the project with the BAE script to bring it over";

// ---------------------------------------------------------------- RIFX

/// One chunk: a leaf with data, or a `LIST` with its type and children.
#[derive(Debug)]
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

/// Chunks in `data`; LIST bodies are read recursively (but `btdk`, which is
/// raw data).
fn parse_chunks(data: &[u8], depth: usize) -> Result<Vec<Chunk<'_>>, Error> {
    if depth > 64 {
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

fn set(spec: &mut PrimSpec, attr: &str, value: Value) {
    spec.attrs
        .insert(attr.to_owned(), AttrSpec::with_value(value));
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
    width: u32,
    height: u32,
    file: Option<String>,
    /// Movies: length in seconds and frame rate.
    duration: Option<f64>,
    fps: Option<f64>,
}

fn footage(item: &Chunk<'_>) -> Option<Footage> {
    let pin = item.list_child(b"Pin ")?;
    let sspc = Fields(pin.child(b"sspc")?.data);
    let kind = sspc.0.get(22..26)?;
    let width = sspc.u32(30)?;
    let height = sspc.u32(34)?;
    let opti = pin.child(b"opti").map(|c| Fields(c.data));
    if kind == b"Soli" {
        // ARGB floats after the "Soli" tag, then the solid's name.
        let o = opti?;
        let (a, r, g, b) = (o.f32(10)?, o.f32(14)?, o.f32(18)?, o.f32(22)?);
        return Some(Footage {
            solid: Some([f64::from(r), f64::from(g), f64::from(b), f64::from(a)]),
            width,
            height,
            file: None,
            duration: None,
            fps: None,
        });
    }
    let file = pin
        .list_child(b"Als2")
        .and_then(|a| a.child(b"alas"))
        .and_then(|a| serde_json::from_slice::<serde_json::Value>(a.data).ok())
        .and_then(|v| v.get("fullpath")?.as_str().map(str::to_owned));
    // Movies: frames / rate, and the rate as 16.16 (stills: 0).
    let duration = sspc.ratio(38, 42).filter(|d| *d > 0.0);
    let fps = sspc
        .u32(58)
        .map(|f| f64::from(f) / 65536.0)
        .filter(|f| *f > 0.0 && duration.is_some());
    Some(Footage {
        solid: None,
        width,
        height,
        file,
        duration,
        fps,
    })
}

/// The name AE shows for an unnamed footage item: the solid's name, or the
/// file name.
fn footage_name(item: &Chunk<'_>, f: &Footage) -> String {
    if f.solid.is_some()
        && let Some(o) = item
            .list_child(b"Pin ")
            .and_then(|p| p.child(b"opti"))
            .map(|c| Fields(c.data))
    {
        return o.cstr(26, 256);
    }
    f.file
        .as_deref()
        .and_then(|p| p.rsplit('/').next())
        .unwrap_or("Footage")
        .to_owned()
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

/// Reads an `.aep` file's bytes as an interchange document; `file_name`
/// names the project (the folder it is imported into).
pub fn read_aep(bytes: &[u8], file_name: &str) -> Result<Interchange, Error> {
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
    let mut reader = Reader {
        items,
        by_id,
        report: Vec::new(),
        param_types: types,
    };
    reader.assign_paths();

    let mut doc = Interchange::new(Generator {
        name: "bae-aep-reader".into(),
        version: crate::format::FORMAT_VERSION.into(),
    });
    doc.source = Some(Source {
        project_path: None,
        project_name: Some(file_name.to_owned()),
    });
    let folders = reader.folders();
    let assets = reader.assets();
    let comps = reader.comps();
    for (name, list) in [("folders", folders), ("assets", assets), ("comps", comps)] {
        if !list.is_empty() {
            doc.prims.push(container(name, list));
        }
    }
    doc.report.unsupported = reader.report;
    Ok(doc)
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
        set(&mut spec, "name", Value::String(it.name.clone()));
        set(&mut spec, "label", Value::Int(it.label));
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
                    if let Some(c) = f.solid {
                        set(&mut t.spec, "kind", Value::Enum("solid".into()));
                        set(&mut t.spec, "solid_color", Value::Color(c));
                    } else {
                        set(&mut t.spec, "kind", Value::Enum("footage".into()));
                        if let Some(file) = &f.file {
                            set(&mut t.spec, "file:original", Value::String(file.clone()));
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
        out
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
        if let (Some(n), Some(d)) = (cd.u32(144), cd.u32(148))
            && d > 0
        {
            set(s, "pixel_aspect", Value::Float(f64::from(n) / f64::from(d)));
        }
        set(s, "frame_rate", Value::FrameRate(rate));
        let duration = ticks(44).unwrap_or(0.0);
        set(s, "duration", time(duration));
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
        if let Some(a) = cd.u32(172) {
            set(s, "shutter_angle", Value::Float(f64::from(a)));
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
        let comp_size = it.size.unwrap_or((0, 0));

        // Layers, topmost first; ids to prim names for parents and mattes.
        let lists: Vec<&Chunk<'_>> = chunk
            .children
            .iter()
            .filter(|c| c.is_list(b"Layr"))
            .collect();
        let mut names: Vec<String> = Vec::new();
        let mut ids: HashMap<u32, String> = HashMap::new();
        let infos: Vec<LayerInfo> = lists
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
                comp_size,
                &mut report,
            ));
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
        comp_size: (u32, u32),
        report: &mut Vec<ReportItem>,
    ) -> PrimTree {
        let mut spec = PrimSpec::def(PrimType::LAYER);
        let s = &mut spec;
        set(s, "name", Value::String(info.name.clone()));
        set(s, "kind", Value::Enum(info.kind.into()));
        set(s, "label", Value::Int(i64::from(info.label)));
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
            ("ae:effectsActive", info.flags.effects),
        ] {
            // Cameras and lights have only the video, solo, shy and lock switches.
            if av || matches!(attr, "enabled" | "solo" | "shy" | "locked") {
                set(s, attr, Value::Bool(on));
            }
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
        if info.kind == "light"
            && let Some(t) = ["parallel", "spot", "point", "ambient"].get(usize::from(info.light))
        {
            set(s, "light:type", Value::Enum((*t).into()));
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
        let mut props = Props::default();
        if let Some(root) = list.list_child(b"tdgp") {
            walk_group(root, &mut Vec::new(), &mut props);
        }
        for mn in NOT_READ {
            if props.groups.iter().any(|g| g == mn) {
                let used = match *mn {
                    // Lists every layer has: report only when there is something in them.
                    "ADBE Mask Parade" | "ADBE Root Vectors Group" => {
                        props.non_empty.iter().any(|g| g == mn)
                    }
                    "ADBE Time Remapping" => {
                        props.values.contains_key("ADBE Time Remapping")
                            && props.keyed.iter().any(|k| k == "ADBE Time Remapping")
                    }
                    "ADBE Marker" => props.keyed.iter().any(|k| k == "ADBE Marker"),
                    _ => true,
                };
                if used {
                    unsupported(report, layer_path, Some(mn), NOT_READ_YET);
                }
            }
        }
        let separated = props.separated;
        if separated {
            set(s, "transform:separate_dimensions", Value::Bool(true));
        }
        // A sourced layer's anchor point is stored as a fraction of the
        // source's size (x of the width, y and z of the height).
        let source_size = source.and_then(|src| {
            src.footage
                .as_ref()
                .map(|f| (f.width, f.height))
                .or(src.size)
        });
        for mn in TRANSFORM {
            let key = names::encode_names(&["ADBE Transform Group", mn]);
            let units = match (*mn, source_size) {
                ("ADBE Anchor Point", Some((w, h)))
                    if matches!(info.kind, "solid" | "adjustment" | "footage" | "pre_comp") =>
                {
                    [f64::from(w), f64::from(h), f64::from(h)]
                }
                _ if PERCENT_AS_FRACTION.contains(mn) => [100.0; 3],
                _ => [1.0; 3],
            };
            let attr = match props.transform.remove(*mn) {
                Some(raw) => raw.into_attr(mn, units, &clock, info, report, layer_path),
                None => default_transform(mn, info, source, comp_size).map(AttrSpec::with_value),
            };
            if let Some(a) = attr {
                s.attrs.insert(key, a);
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
                names::encode_names(&["ADBE Transform Group", "ADBE Position"]),
                AttrSpec::with_value(combined),
            );
        }
        // Effects: points are a fraction of the layer's size (its source's,
        // or the comp's for text and shape layers).
        let mut children = Vec::new();
        if let Some(parade) = list
            .list_child(b"tdgp")
            .and_then(|root| root.group_item("ADBE Effect Parade"))
        {
            let (w, h) = source_size.unwrap_or(comp_size);
            let fx = Effects {
                types: &self.param_types,
                layer_path,
                size: [f64::from(w), f64::from(h), f64::from(h)],
                layer_ref: &layer_ref,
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

// ---------------------------------------------------------------- effects

/// What a layer's effects are read with.
struct Effects<'r> {
    types: &'r HashMap<String, u8>,
    layer_path: &'r str,
    /// What point parameters are a fraction of (x of the width, y and z of
    /// the height).
    size: [f64; 3],
    layer_ref: &'r dyn Fn(u32) -> Option<bae_model::PrimPath>,
    clock: &'r Clock,
    layer: &'r LayerInfo,
}

/// An effect parameter's type (the SDK's `PF_ParamType`, from `pard`).
const PARAM_LAYER: u8 = 0;
const PARAM_COLOR: u8 = 5;
const PARAM_POINT: u8 = 6;
const PARAM_POINT_3D: u8 = 18;
/// Slider, fixed slider, angle, checkbox, popup, float slider: one number.
const PARAM_SCALARS: &[u8] = &[1, 2, 3, 4, 7, 10];
/// No value to read: group markers, buttons, the built-in group.
const PARAM_NO_VALUE: &[u8] = &[9, 13, 14, 15];

impl Effects<'_> {
    /// The effect instances in the `ADBE Effect Parade` group, in order.
    fn read(&self, parade: &Chunk<'_>, report: &mut Vec<ReportItem>) -> Vec<PrimTree> {
        let mut out: Vec<PrimTree> = Vec::new();
        let mut current: Option<String> = None;
        for c in &parade.children {
            if c.is(b"tdmn") {
                let mn = Fields(c.data).cstr(0, c.data.len());
                current = (mn != "ADBE Group End").then_some(mn);
            } else if c.is_list(b"sspc")
                && let Some(mn) = current.take()
            {
                let taken: Vec<String> = out.iter().map(|t| t.name.clone()).collect();
                out.push(self.effect(&mn, c, &taken, report));
            }
        }
        out
    }

    fn effect(
        &self,
        match_name: &str,
        sspc: &Chunk<'_>,
        taken: &[String],
        report: &mut Vec<ReportItem>,
    ) -> PrimTree {
        let default_name = sspc
            .child(b"fnam")
            .and_then(|f| nested_utf8(f.data))
            .unwrap_or_else(|| match_name.to_owned());
        let group = sspc.list_child(b"tdgp");
        let custom = group
            .and_then(|g| g.child(b"tdsn"))
            .and_then(|n| nested_utf8(n.data))
            .filter(|n| !n.is_empty() && n != "-_0_/-");
        let display = custom.unwrap_or(default_name);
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
        let enabled = group
            .and_then(|g| g.child(b"tdsb"))
            .is_none_or(|sb| Fields(sb.data).u32(0).unwrap_or(1) & 1 != 0);
        set(&mut spec, "enabled", Value::Bool(enabled));
        if let Some(g) = group {
            self.params(g, &mut spec, &path, report);
        }
        PrimTree {
            name,
            spec,
            children: Vec::new(),
        }
    }

    /// Parameters of an effect group (and of the parameter groups in it).
    fn params(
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
            if mn == "ADBE Effect Built In Params" {
                self.compositing(c, spec, path, report);
            } else if c.is_list(b"tdgp") {
                self.params(c, spec, path, report);
            } else if c.is_list(b"tdbs") {
                self.param(&mn, c, self.types.get(&mn).copied(), spec, path, report);
            }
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
        // "<effect matchName>-0007" is parameter 7; 0 is the effect's own layer.
        let Some(id) = mn
            .rsplit_once('-')
            .map(|(_, id)| id)
            .filter(|id| id.len() == 4 && id.bytes().all(|b| b.is_ascii_digit()))
        else {
            unsupported(report, path, Some(mn), NOT_READ_YET);
            return;
        };
        if id == "0000" {
            return;
        }
        let key = format!("param:{id}");
        let attr = match ty {
            Some(PARAM_LAYER) => tdbs
                .child(b"tdpi")
                .and_then(|i| Fields(i.data).u32(0))
                .and_then(|id| (self.layer_ref)(id))
                .map(|p| AttrSpec::with_value(Value::PrimRef(p))),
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
            // Custom data (Curves, Levels…), mask references, unknown kinds.
            _ => {
                unsupported(report, path, Some(mn), NOT_READ_YET);
                None
            }
        };
        if let Some(a) = attr {
            spec.attrs.insert(key, a);
        }
    }

    /// Compositing Options (`ADBE Effect Built In Params`): Effect Opacity
    /// and the GPU switch, stored as shown.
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
                    let key = names::encode_names(&["ADBE Effect Built In Params", &mn]);
                    spec.attrs.insert(key, a);
                }
            } else if c.list.is_some() {
                // Mask references and anything newer.
                unsupported(report, path, Some(&mn), NOT_READ_YET);
            }
        }
    }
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

/// AE's value for a Transform property the file leaves out.
fn default_transform(
    mn: &str,
    info: &LayerInfo,
    source: Option<&Item<'_>>,
    comp: (u32, u32),
) -> Option<Value> {
    let center = |(w, h): (u32, u32)| Value::Vec3([f64::from(w) / 2.0, f64::from(h) / 2.0, 0.0]);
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

/// A comp's clock: ticks per second and AE's (decimal) frame rate.
#[derive(Clone, Copy)]
struct Clock {
    base: f64,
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
    enabled: bool,
    audio: bool,
    effects: bool,
    motion_blur: bool,
    locked: bool,
    shy: bool,
    collapse: bool,
    solo: bool,
    three_d: bool,
    adjustment: bool,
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
    /// Lights: parallel, spot, point, ambient.
    light: u8,
}

impl LayerInfo {
    fn read(list: &Chunk<'_>, reader: &Reader<'_>) -> Self {
        let f = Fields(list.child(b"ldta").map_or(&[][..], |c| c.data));
        let flags = LayerFlags {
            guide: f.bit(37, 1),
            null: f.bit(38, 7),
            solo: f.bit(38, 3),
            three_d: f.bit(38, 2),
            adjustment: f.bit(38, 1),
            enabled: f.bit(39, 0),
            audio: f.bit(39, 1),
            effects: f.bit(39, 2),
            motion_blur: f.bit(39, 3),
            locked: f.bit(39, 5),
            shy: f.bit(39, 6),
            collapse: f.bit(39, 7),
        };
        let source = f.u32(40).filter(|s| *s != 0 && *s != u32::MAX);
        let src = source.and_then(|s| reader.item(s));
        let kind = match f.u8(131).unwrap_or(0) {
            1 => "light",
            2 => "camera",
            3 => "text",
            4 => "shape",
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
                Some(_) => "footage",
                None => "null",
            },
        };
        let mut name = list.utf8().unwrap_or_default();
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
        }
    }
}

// ---------------------------------------------------------------- properties

/// What a layer's property tree holds (the parts read so far).
#[derive(Default)]
struct Props<'a> {
    /// Transform properties by matchName.
    transform: HashMap<String, RawProp<'a>>,
    /// Named groups present (matchNames).
    groups: Vec<String>,
    /// Indexed groups with something in them.
    non_empty: Vec<String>,
    /// Properties with keyframes (matchNames).
    keyed: Vec<String>,
    values: HashMap<String, ()>,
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
    expression: Option<String>,
}

fn walk_group<'a>(group: &'a Chunk<'a>, path: &mut Vec<String>, props: &mut Props<'a>) {
    let mut current: Option<String> = None;
    for c in &group.children {
        if c.is(b"tdmn") {
            let mn = Fields(c.data).cstr(0, c.data.len());
            current = (mn != "ADBE Group End").then_some(mn);
            continue;
        }
        let Some(mn) = current.clone() else {
            continue;
        };
        if c.is_list(b"tdgp") {
            if path.is_empty() {
                props.groups.push(mn.clone());
            }
            let has_items = c
                .children
                .iter()
                .any(|k| k.is(b"tdmn") && Fields(k.data).cstr(0, k.data.len()) != "ADBE Group End");
            if has_items {
                props.non_empty.push(mn.clone());
            }
            path.push(mn);
            walk_group(c, path, props);
            path.pop();
            current = None;
        } else if c.is_list(b"tdbs") || c.is_list(b"otst") {
            let raw = raw_prop(c);
            if path.is_empty() {
                props.groups.push(mn.clone());
            }
            if raw
                .keys
                .is_some_and(|(h, _)| Fields(h).u32(8).unwrap_or(0) > 0)
            {
                props.keyed.push(mn.clone());
            }
            props.values.insert(mn.clone(), ());
            if path.len() == 1 && path[0] == "ADBE Transform Group" {
                if mn == "ADBE Position"
                    && let Some(sb) = c
                        .child(b"tdsb")
                        .or_else(|| c.list_child(b"tdbs").and_then(|t| t.child(b"tdsb")))
                {
                    props.separated = Fields(sb.data).u32(0).unwrap_or(0) & 0x800 != 0;
                }
                props.transform.insert(mn, raw);
            }
            current = None;
        } else if c.is_list(b"mrst") || c.is_list(b"LIST") {
            // Markers and other lists: noted by name only.
            if path.is_empty() {
                props.groups.push(mn.clone());
            }
        }
    }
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
    let expression = tdbs
        .children
        .iter()
        .filter(|k| k.is(b"Utf8"))
        .map(|k| String::from_utf8_lossy(k.data).into_owned())
        .find(|s| !s.is_empty() && s != "-_0_/-");
    RawProp {
        tdb4: tdbs.child(b"tdb4").map(|t| t.data),
        cdat: tdbs.child(b"cdat").map(|t| t.data),
        keys,
        orientation,
        expression,
    }
}

impl RawProp<'_> {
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
        let scale = units[0];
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
        let mut spec = AttrSpec::default();
        if let Some(e) = &self.expression {
            spec.expression = Some(Expression::new(e.clone()));
        }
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
        let size = Fields(header).u32(16).unwrap_or(0) as usize;
        let spatial = self.spatial(mn);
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
            let interp = |b: Option<u8>| match b {
                Some(2) => Interpolation::Bezier,
                Some(3) => Interpolation::Hold,
                _ => Interpolation::Linear,
            };
            let flags16 = item.u16(6).unwrap_or(0);
            let mut flags = KeyframeFlags {
                temporal_continuous: flags16 & (1 << 3) != 0,
                temporal_auto_bezier: flags16 & (1 << 4) != 0,
                roving: flags16 & (1 << 5) != 0,
                ..Default::default()
            };
            let ease = |speed: f64, influence: f64| Ease {
                speed: speed * scale,
                // Never set (linear keys): AE reports 16.67 %.
                influence: if influence > 0.0 {
                    influence * 100.0
                } else {
                    100.0 / 6.0
                },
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
                    vec![ease(e(16), e(24))],
                    vec![ease(e(32), e(40))],
                    None,
                    None,
                )
            } else if spatial {
                let n = if size >= 128 { 3 } else { 2 };
                let at = |i: usize| item.f64(16 + i * 8).unwrap_or(0.0);
                flags.spatial_continuous = item.bit(11, 0);
                flags.spatial_auto_bezier = item.bit(11, 1);
                let v: Vec<f64> = (0..n).map(|i| at(5 + i)).collect();
                let tan = |o: usize| {
                    let t: Vec<f64> = (0..n).map(|i| at(5 + o + i) * units[i]).collect();
                    [t[0], t[1], if n == 3 { t[2] } else { 0.0 }]
                };
                (
                    v,
                    vec![ease(at(1), at(2))],
                    vec![ease(at(3), at(4))],
                    Some(tan(n)),
                    Some(tan(2 * n)),
                )
            } else {
                let n = dims;
                let at = |i: usize| item.f64(8 + i * 8).unwrap_or(0.0);
                let v: Vec<f64> = (0..n).map(at).collect();
                let eases = |o: usize| -> Vec<Ease> {
                    (0..n)
                        .map(|i| ease(at(o * n + i), at((o + 1) * n + i)))
                        .collect()
                };
                (v, eases(1), eases(3), None, None)
            };
            let layer_seconds = f64::from(ticks) / clock.base;
            let comp_seconds = layer.start + layer_seconds * layer.stretch / 100.0;
            // Roving keys sit wherever AE spaced them: not on frames.
            let comp_seconds = if flags.roving {
                comp_seconds
            } else {
                clock.snap(comp_seconds)
            };
            let t = Time((comp_seconds * Time::FLICKS_PER_SECOND as f64).round() as i64);
            spec.keyframes.insert(
                t,
                Keyframe {
                    value: value_of(&value),
                    interp_in: interp(item.u8(4)),
                    interp_out: interp(item.u8(5)),
                    ease_in,
                    ease_out,
                    spatial_in,
                    spatial_out,
                    flags,
                    label: ((flags16 >> 6) & 0x1F) as u8,
                },
            );
        }
        Some(spec)
    }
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
    fn garbage_is_an_error_not_a_panic() {
        assert!(read_aep(b"", "x").is_err());
        assert!(read_aep(b"RIFX\0\0\0\x10Egg!LIST\xff\xff\xff\xff", "x").is_err());
        // A valid header with no project folder.
        assert!(read_aep(b"RIFX\0\0\0\x04Egg!", "x").is_err());
        let mut fuzz = b"RIFX\0\0\0\x20Egg!LIST\0\0\0\x14FoldLIST\0\0\0\x08Item".to_vec();
        fuzz.extend_from_slice(&[0; 8]);
        assert!(read_aep(&fuzz, "x").is_ok());
    }

    #[test]
    fn blend_modes_are_tokens_bae_knows() {
        for (_, t) in BLEND_MODES {
            assert!(bae_model::schema::BLEND_MODES.contains(t), "{t}");
        }
    }
}

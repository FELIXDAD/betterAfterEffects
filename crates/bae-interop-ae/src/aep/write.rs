//! AE 26 RIFX encoding. All offsets are relative to the chunk payload.
//! Layouts measured from our own AE 26 projects, not a project template.
use super::versions::{self, FORMAT, VERSION};
use super::{
    BLEND_MODES, LETTERS_ORIENT, LIGHT_TYPES, QUALITIES, TRACK_MATTES, TRANSFORM, default_camera,
    footage_colors, format_error, settings, trackers,
};
use crate::mapping::mesh;
use crate::{Error, Interchange, names};
use bae_model::{AttrSpec, FrameRate, Interpolation, Keyframe, PrimTree, PrimType, Time, Value};
use std::collections::{BTreeMap, HashMap};

mod ae_params;
mod check;
mod definitions;
mod effects;
mod essential;
mod layer_styles;
mod leave_out;
mod paint;
mod param_names;
mod property;
mod puppet;
mod streams;
mod text;
pub use text::illustrator_text_data;

use definitions::Definitions;

pub use check::{NotWritable, Unwritable, unread, unwritable};
pub use effects::{EffectDefs, missing_ae_params};
pub(super) use effects::{new_state, on_own_layer, with_aes_kind};
pub use leave_out::without_unwritable;
pub(super) use text::fingerprint;
type Result<T> = std::result::Result<T, Error>;

/// Whether effect `mn` comes with After Effects.
pub(super) fn is_aes_own(mn: &str) -> bool {
    effects::ae_params(mn).is_some()
}

fn put<const N: usize>(b: &mut [u8], at: usize, bytes: [u8; N]) {
    b[at..at + N].copy_from_slice(&bytes);
}
fn word(b: &mut [u8], at: usize, n: u32) {
    put(b, at, n.to_be_bytes());
}
fn double(b: &mut [u8], at: usize, n: f64) {
    put(b, at, n.to_be_bytes());
}
fn fixed(b: &mut [u8], s: &str) {
    let mut n = s.len().min(b.len() - 1);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    b[..n].copy_from_slice(&s.as_bytes()[..n]);
}

/// A layer's option groups, written from its `ae:` attributes as the
/// reader keeps them (`super::OPTION_GROUPS`).
const OPTION_GROUPS: [&str; 6] = [
    "ADBE Camera Options Group",
    "ADBE Light Options Group",
    "ADBE Audio Group",
    "ADBE Material Options Group",
    "ADBE Extrsn Options Group",
    "ADBE Plane Options Group",
];
/// Whether a layer of the record `ldta` is one AE always rasterises
/// continuously (byte 39, bit 7): of text, shapes or a parametric mesh. No one
/// can turn it off in AE, which draws no shape layer without it.
pub(super) fn always_continuous(ldta: &[u8]) -> bool {
    matches!(ldta.get(131), Some(3 | 4 | 7))
}

/// Whether the record `ldta` is of a light as BAE wrote it until 0.2.2: not
/// turned to its point of interest, as BAE draws it and every new light of AE's
/// is. AE has every camera and light in 3D (byte 38, bit 2), which BAE left out.
pub(super) fn light_not_aimed(ldta: &[u8]) -> bool {
    ldta.get(131) == Some(&1) && ldta[38] & 0b0100_0101 == 0
}

/// The double at `ldta` byte 152 of every camera AE 26.2.1 writes, whatever
/// the comp's size.
const CAMERA_152: f64 = f64::from_bits(0x4059_8306_0c18_3062);

#[derive(Default)]
pub(super) struct Chunks(pub(super) Vec<u8>);
impl Chunks {
    pub(super) fn leaf(&mut self, tag: &[u8; 4], data: &[u8]) {
        self.0.extend(tag);
        // The outer size is checked before returning any bytes.
        self.0.extend((data.len() as u32).to_be_bytes());
        self.0.extend(data);
        if !data.len().is_multiple_of(2) {
            self.0.push(0);
        }
    }
    pub(super) fn list(&mut self, tag: &[u8; 4], body: Self) {
        self.0.extend(b"LIST");
        self.0.extend(((body.0.len() + 4) as u32).to_be_bytes());
        self.0.extend(tag);
        self.0.extend(&body.0);
        // (A text's data can be of an odd length.)
        if !body.0.len().is_multiple_of(2) {
            self.0.push(0);
        }
    }
    fn number(&mut self, tag: &[u8; 4], n: u32) {
        self.leaf(tag, &n.to_be_bytes());
    }
    pub(super) fn text(&mut self, s: &str) {
        self.leaf(b"Utf8", s.as_bytes());
    }
    /// The comment of an item or a layer, when it has one. AE reads it where
    /// the item (`idta` 57) or the layer (`ldta` 60) says so.
    fn comment(&mut self, t: &PrimTree) {
        if let Some(text) = comment(t) {
            self.leaf(b"cmta", &[text.as_bytes(), &[0, 0]].concat());
        }
    }
    /// The expression of the property whose `tdbs` this is, its `tdb4`
    /// already in it: byte 120 there says it has one, 119 that it is
    /// turned off.
    fn expression(&mut self, a: &AttrSpec) {
        let Some(e) = &a.expression else {
            return;
        };
        let mut at = 0;
        while let Some(&[t, d, b, n, a, x, y, z]) = self.0[at..].first_chunk() {
            let size = u32::from_be_bytes([a, x, y, z]) as usize;
            if [t, d, b, n] == *b"tdb4" {
                self.0[at + 8 + 119] = u8::from(!e.enabled);
                self.0[at + 8 + 120] = 1;
                break;
            }
            at += 8 + size.next_multiple_of(2);
        }
        self.text(&e.source);
    }
    fn view(&mut self) {
        self.number(b"fvdv", 3);
        self.leaf(b"fiop", &[0]);
        self.number(b"ftts", 0);
        self.leaf(b"foac", &[0]);
        self.leaf(b"fiac", &[0]);
        self.leaf(b"fipc", &[0; 2]);
        self.number(b"fifl", 0);
    }
    fn layer(&mut self, tag: &[u8; 4], body: Self) {
        self.list(tag, body);
        self.view();
        self.view();
    }
    /// Its header says for how many records AE sets room aside, `alignment`
    /// at a time. With less than there are, AE says the file is damaged and
    /// does not open it (6 keyframes with room for 4).
    fn records(&mut self, size: u32, alignment: u32, data: &[u8]) {
        let count = (data.len() / size as usize) as u32;
        let group = count.div_ceil(alignment).max(1);
        let mut list = Self::default();
        let mut h = [0; 52];
        word(&mut h, 0, 0x00d00bee);
        word(&mut h, 8, count);
        for (i, n) in [group, size, alignment, 1, alignment * group]
            .into_iter()
            .enumerate()
        {
            word(&mut h, 12 + i * 4, n);
        }
        list.leaf(b"lhd3", &h);
        if !data.is_empty() {
            list.leaf(b"ldat", data);
        }
        self.list(b"list", list);
    }
}

/// In place of what BAE cannot write, in the two projections a file's changes
/// are found from ([`encode_edits`]): the same in both, it stays as the file
/// has it. One that gets into the file says that it cannot be done.
pub(super) const MARK: &[u8; 30] = b"!bae\0\0\0\x16cannot be written here";

impl Chunks {
    /// A mark for `what`, the property `name`.
    fn mark(&mut self, name: &str, list: &[u8; 4], what: &dyn std::fmt::Debug) {
        let mut mark = Self::default();
        mark.0.extend(MARK);
        mark.leaf(b"what", format!("{what:?}").as_bytes());
        self.match_name(name);
        self.list(list, mark);
    }
}

pub(super) fn value<'a>(t: &'a PrimTree, k: &str) -> Option<&'a Value> {
    t.spec.attrs.get(k)?.value.as_ref()
}
fn comment(t: &PrimTree) -> Option<&str> {
    string(t, super::COMMENT).filter(|c| !c.is_empty())
}
pub(super) fn string<'a>(t: &'a PrimTree, k: &str) -> Option<&'a str> {
    value(t, k)?.as_str()
}
fn number(t: &PrimTree, k: &str, d: f64) -> f64 {
    value(t, k).and_then(Value::as_f64).unwrap_or(d)
}
pub(super) fn flag(t: &PrimTree, k: &str, d: bool) -> bool {
    value(t, k).and_then(Value::as_bool).unwrap_or(d)
}
/// What AE calls the numbered sequence `t` by itself.
fn sequence_name(t: &PrimTree) -> Option<String> {
    let pattern = string(t, "sequence:pattern").filter(|p| p.contains('#'))?;
    let first = number(t, "sequence:first_frame", 0.) as i64;
    let last = first + (sequence_length(t) - 1).max(0);
    let part = flag(t, "sequence:part", false);
    Some(bae_model::asset::sequence_name(
        pattern,
        (first, last),
        part,
    ))
}
/// Whether `t` has the name AE gives footage by itself: its file's, a
/// sequence's frames (`frame_[0010-0019].png`), or a PSD's layer and the
/// file (`layer/file.psd`). That one follows the layer: once it is another
/// layer, the name has to be written for the item to keep it.
fn named_after_file(t: &PrimTree) -> bool {
    let Some(path) = string(t, "file:original") else {
        return sequence_name(t).as_deref() == Some(name(t));
    };
    let file = split_path(path).1;
    match psd_layer(t, path).filter(|l| !l.name.is_empty()) {
        Some(layer) => name(t) == format!("{}/{file}", layer.name),
        None => file == name(t) || sequence_name(t).as_deref() == Some(name(t)),
    }
}
/// How many frames the numbered sequence `t` has.
fn sequence_length(t: &PrimTree) -> i64 {
    let (_, rate) = timing_of(t);
    (time(t, "duration", 0.) * rate.3).round() as i64
}
fn time(t: &PrimTree, k: &str, d: f64) -> f64 {
    value(t, k)
        .and_then(Value::as_time)
        .map_or(d, |v| v.as_seconds())
}
fn name(t: &PrimTree) -> &str {
    string(t, "name").unwrap_or(&t.name)
}
pub(super) fn children<'a>(trees: &'a [PrimTree], key: &str) -> &'a [PrimTree] {
    trees
        .iter()
        .find(|t| t.name == key)
        .map_or(&[], |t| &t.children)
}
fn reference<'a>(t: &'a PrimTree, key: &str) -> Option<&'a str> {
    value(t, key)?.as_prim_ref().map(|p| p.as_str())
}
/// A comp's or footage item's size; 1920 by 1080 for footage BAE never saw
/// the file of.
fn size(t: &PrimTree) -> (u16, u16) {
    let unknown = |k| value(t, k).is_none();
    let asset = t.spec.prim_type.as_ref() == Some(&PrimType::ASSET);
    if asset && (unknown("width") || unknown("height")) {
        return (1920, 1080);
    }
    let dimension = |k| number(t, k, 0.).clamp(1., 30000.) as u16;
    (dimension("width"), dimension("height"))
}
/// A time as AE keeps a layer's start, in and out points: seconds as a
/// fraction, `base` ticks when it falls on one, else the simplest fraction
/// within one BAE time unit.
pub(super) fn time_pair(b: &mut [u8], at: usize, seconds: f64, base: u32) {
    let ticks = seconds * f64::from(base);
    let exact = simplest_fraction(seconds.abs(), 1. / 705_600_000., u64::from(i32::MAX as u32))
        .filter(|(n, _)| (ticks - ticks.round()).abs() >= 1e-6 && *n <= i32::MAX as u32);
    // A time later than AE has is as late as there is room for.
    let (num, den) = match exact {
        Some((n, d)) => (if seconds < 0. { -(n as i32) } else { n as i32 }, d),
        None => (ticks.round() as i32, base),
    };
    word(b, at, num as u32);
    word(b, at + 4, den);
}

/// The pixel aspect ratio as AE keeps it: a fraction (4:3 HDV is 4/3, not
/// 1.3333), the simplest one within 1e-9 whose denominator is at most 10000.
fn aspect(b: &mut [u8], at: usize, t: &PrimTree) {
    let (num, den) = fraction(number(t, "pixel_aspect", 1.));
    word(b, at, num);
    word(b, at + 4, den);
}
fn fraction(x: f64) -> (u32, u32) {
    simplest_fraction(x, 1e-9, 10000).unwrap_or(((x * 10000.).round() as u32, 10000))
}
/// The simplest fraction within `tolerance` of `x` (not negative) whose
/// denominator is at most `max_den` (continued fraction convergents).
fn simplest_fraction(x: f64, tolerance: f64, max_den: u64) -> Option<(u32, u32)> {
    let (mut h, mut h1, mut k, mut k1) = (1u64, 0u64, 0u64, 1u64);
    let mut r = x;
    loop {
        let a = r.floor();
        let (h2, k2) = (a as u64 * h + h1, a as u64 * k + k1);
        if k2 > max_den || h2 > u64::from(u32::MAX) {
            break;
        }
        (h1, h) = (h, h2);
        (k1, k) = (k, k2);
        if (x - h as f64 / k as f64).abs() < tolerance || r - a < 1e-12 {
            break;
        }
        r = 1. / (r - a);
    }
    (k > 0).then_some((h as u32, k as u32))
}
fn switches(b: &mut [u8], t: &PrimTree, flags: &[(usize, u8, &str, bool)]) {
    for &(at, bit, k, d) in flags {
        if flag(t, k, d) {
            b[at] |= 1 << bit;
        }
    }
}

#[derive(Clone, Copy)]
struct Timing {
    base: u32,
    start: f64,
    stretch: f64,
    /// Whether it is for a preset (`.ffx`): AE takes from one what is not
    /// hidden, and its paths are in pixels ([`streams`]).
    preset: bool,
}
impl Timing {
    fn ticks(self, seconds: f64) -> Result<u32> {
        // One later than AE has is as late as there is room for.
        let ticks = (seconds * f64::from(self.base)).round();
        Ok(ticks as i32 as u32)
    }
    fn local(self, seconds: f64) -> Result<u32> {
        self.ticks((seconds - self.start) * 100. / self.stretch)
    }
    fn pair(self, b: &mut [u8], at: usize, ticks: u32) {
        word(b, at, ticks);
        word(b, at + 4, self.base);
    }
    /// Whether the layer plays backwards (its layer time runs against comp
    /// time).
    fn reversed(self) -> bool {
        self.stretch < 0.
    }
    /// Keys in layer-time order, as AE keeps them: on a reversed layer the
    /// latest comp time comes first.
    fn in_layer_order(self, keys: &BTreeMap<Time, Keyframe>) -> Vec<(Time, &Keyframe)> {
        let mut keys: Vec<_> = keys.iter().map(|(t, k)| (*t, k)).collect();
        if self.reversed() {
            keys.reverse();
        }
        keys
    }
}

struct Index<'a> {
    // In a pair of projections, unchanged sources and property groups are
    // owned entirely by the original RIFX tree. They need no encoder.
    /// Whether to mark what cannot be written ([`MARK`]) instead of failing.
    marks: bool,
    /// Whether to write effect parameters at their defaults too: into a file
    /// that has definitions of its own, with other defaults than BAE's, and
    /// into a preset, which another layer has other defaults for.
    defaults: bool,
    /// The id of a footage item for layers whose source is not there.
    missing: Option<u32>,
    ids: HashMap<String, u32>,
    trees: HashMap<String, &'a PrimTree>,
    folders: HashMap<String, Vec<String>>,
    next: u32,
    /// What effects are written from.
    defs: &'a Definitions<'a>,
    /// What the ids of published properties are made with ([`essential`]).
    salt: u64,
    /// The configuration of a project OCIO manages the colors of.
    ocio: Option<std::sync::Arc<bae_color::ocio::Config>>,
}
/// The items and layers of `doc` by path: what has an id of AE's.
fn numbered_prims(doc: &Interchange) -> Vec<(String, &PrimTree)> {
    let mut paths = Vec::new();
    for group in ["comps", "assets", "folders"] {
        for t in children(&doc.prims, group) {
            let path = format!("/{group}/{}", t.name);
            for l in children(&t.children, "layers") {
                paths.push((format!("{path}/layers/{}", l.name), l));
            }
            paths.push((path, t));
        }
    }
    paths
}

/// AE's id of each: its own (of two with the same, a copy, the one `known`
/// to have it), the one its path is `known` by, or a new one from `free` on.
/// Then the next free one.
fn assign(
    paths: &[(String, &PrimTree)],
    known: &HashMap<String, u32>,
    free: u32,
) -> (HashMap<String, u32>, u32) {
    let own = |t: &PrimTree| {
        let id = number(t, bae_model::AE_ID, number(t, "ae:id", 0.)) as u32;
        (1..i32::MAX as u32).contains(&id).then_some(id)
    };
    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut used = std::collections::HashSet::new();
    let mut take = |path: &String, id: Option<u32>| {
        if let Some(id) = id
            && !ids.contains_key(path)
            && used.insert(id)
        {
            ids.insert(path.clone(), id);
        }
    };
    for (path, t) in paths {
        take(path, own(t).filter(|id| known.get(path) == Some(id)));
    }
    for (path, t) in paths {
        take(path, own(t));
    }
    for (path, t) in paths {
        take(path, known.get(path).copied().filter(|_| own(t).is_none()));
    }
    let mut next = used.iter().max().map_or(1, |id| id + 1).max(free);
    for (path, _) in paths {
        if !ids.contains_key(path) {
            ids.insert(path.clone(), next);
            next += 1;
        }
    }
    (ids, next)
}

/// The id a thing has in the project (0: none) where the one of the file
/// (`ae:id`) is another, in an [`Interchange`] from [`with_ids`]. A project
/// nothing was changed in is the same with its ids as without.
pub(super) const OWN_ID: &str = "ae:own_id";

pub(super) fn id_in(t: &PrimTree, attr: &str) -> Option<u32> {
    let id = number(t, attr, 0.) as u32;
    (1..i32::MAX as u32).contains(&id).then_some(id)
}

/// `doc` with an id of AE's for everything that has one in an `.aep`: what is
/// written with them can be found in the file again ([`encode_edits`]).
/// `before`: the project as it was written or read last, and that file.
///
/// What is in the file keeps its id there, found by the one it has in the
/// project (folders BAE keeps comps in have none there: by their paths). What
/// is new has its own, unless the file has that for something else: the
/// project counts neither those folders nor each comp's views, which take
/// ids in the file. AE does not open one with an id twice.
pub fn with_ids(mut doc: Interchange, before: Option<(&Interchange, &[u8])>) -> Interchange {
    show_missing(&mut doc);
    let own = |t: &PrimTree| id_in(t, bae_model::AE_ID).or(id_in(t, "ae:id"));
    // The project gives the id of what was deleted again: not to be taken for
    // the same thing when it is of another kind.
    fn kind(t: &PrimTree) -> (Option<&PrimType>, Option<&str>) {
        (t.spec.prim_type.as_ref(), string(t, "kind"))
    }
    let (mut by_path, mut by_own) = (HashMap::new(), HashMap::new());
    let mut in_file = std::collections::HashSet::new();
    if let Some((before, file)) = before {
        let prims = numbered_prims(before);
        (by_path, _) = assign(&prims, &HashMap::new(), 1);
        for (path, t) in &prims {
            let from_us = t.spec.attrs.contains_key(OWN_ID);
            if let Some(own) = if from_us { id_in(t, OWN_ID) } else { own(t) } {
                by_own.entry(own).or_insert((by_path[path], *t));
            }
        }
        in_file = super::update::ids(file);
    }
    let prims = numbered_prims(&doc);
    let mut ids: HashMap<String, (u32, Option<u32>)> = HashMap::new();
    let mut used = std::collections::HashSet::new();
    let mut take = |path: &String, t: &PrimTree, id: Option<u32>| {
        if let Some(id) = id
            && !ids.contains_key(path)
            && used.insert(id)
        {
            ids.insert(path.clone(), (id, own(t)));
        }
    };
    for (path, t) in &prims {
        let known = match own(t) {
            Some(own) => {
                let known = by_own.get(&own).filter(|(_, was)| kind(was) == kind(t));
                known.map(|(id, _)| *id)
            }
            None => by_path.get(path).copied(),
        };
        take(path, t, known);
    }
    for (path, t) in &prims {
        take(path, t, own(t).filter(|id| !in_file.contains(id)));
    }
    let known = used.iter().chain(&in_file).copied();
    let mut next = super::update::last_of(known);
    for (path, t) in &prims {
        ids.entry(path.clone()).or_insert_with(|| {
            next += 1;
            while used.contains(&next) || in_file.contains(&next) {
                next += 1;
            }
            (next, own(t))
        });
    }

    let set = |t: &mut PrimTree, path: &str| {
        if let Some((id, own)) = ids.get(path) {
            let value = |id: u32| AttrSpec::with_value(Value::Int(i64::from(id)));
            t.spec.attrs.remove(bae_model::AE_ID);
            t.spec.attrs.insert("ae:id".to_owned().into(), value(*id));
            if *own != Some(*id) {
                let own = own.unwrap_or(0);
                t.spec.attrs.insert(OWN_ID.to_owned().into(), value(own));
            }
        }
    };
    for group in &mut doc.prims {
        for t in &mut group.children {
            let path = format!("/{}/{}", group.name, t.name);
            set(t, &path);
            let layers = t.children.iter_mut().filter(|c| c.name == "layers");
            for l in layers.flat_map(|c| &mut c.children) {
                set(l, &format!("{path}/layers/{}", l.name));
            }
        }
    }
    doc
}

/// Whether `layer` is of footage that is not in the project (any more).
fn is_lost(layer: &PrimTree, there: &std::collections::HashSet<String>) -> bool {
    needs_source(string(layer, "kind").unwrap_or("solid"))
        && reference(layer, "source").is_none_or(|s| !there.contains(s))
}

/// Give the layers of `doc` whose footage is not there a placeholder.
fn show_missing(doc: &mut Interchange) {
    let there = numbered_prims(doc).into_iter().map(|(p, _)| p).collect();
    let missing = missing_footage();
    let path = bae_model::PrimPath::new(&format!("/assets/{}", missing.name));
    let source = AttrSpec::with_value(Value::PrimRef(path.expect("a valid name")));
    let mut any = false;
    let comps = doc.prims.iter_mut().filter(|t| t.name == "comps");
    for comp in comps.flat_map(|t| &mut t.children) {
        let layers = comp.children.iter_mut().filter(|c| c.name == "layers");
        for layer in layers.flat_map(|c| &mut c.children) {
            if is_lost(layer, &there) {
                layer.spec.attrs.insert("source".into(), source.clone());
                any = true;
            }
        }
    }
    if !any {
        return;
    }
    if !doc.prims.iter().any(|t| t.name == "assets") {
        doc.prims.push(PrimTree {
            name: "assets".into(),
            spec: bae_model::PrimSpec::default(),
            children: Vec::new(),
        });
    }
    let mut assets = doc.prims.iter_mut().filter(|t| t.name == "assets");
    assets.next().expect("there").children.push(missing);
}

/// The view records after an item of type `ty` (1 a folder, 4 a comp, 7
/// footage): without them AE takes the file for incomplete.
pub(super) fn item_views(ty: u16) -> Vec<u8> {
    let mut out = Chunks::default();
    if ty == 4 {
        let mut fee = Chunks::default();
        fee.leaf(b"ppSn", &150f64.to_be_bytes());
        out.list(b"FEE ", fee);
    }
    if ty != 1 {
        out.view();
    }
    out.0
}

impl<'a> Index<'a> {
    /// `missing`: an item to show for sources that are not there; `known` and
    /// `free`: see [`assign`].
    fn new(
        doc: &'a Interchange,
        defs: &'a Definitions<'a>,
        missing: &'a PrimTree,
        known: &HashMap<String, u32>,
        free: u32,
    ) -> Self {
        let mut index = Index {
            marks: false,
            defaults: false,
            missing: None,
            ids: HashMap::new(),
            trees: HashMap::new(),
            folders: HashMap::new(),
            next: free,
            defs,
            salt: 0,
            ocio: super::color::configuration(doc.root("project")).flatten(),
        };
        let mut paths = numbered_prims(doc);
        for (path, t) in paths.iter().filter(|(p, _)| !p.contains("/layers/")) {
            let folder = reference(t, "ae:parentFolder").unwrap_or("");
            let folder = index.folders.entry(folder.to_owned()).or_default();
            folder.push(path.clone());
        }
        // Layers of footage that is not there (any more) show a placeholder.
        let there = paths.iter().map(|(p, _)| p.clone()).collect();
        let lost =
            |(path, t): &(String, &PrimTree)| path.contains("/layers/") && is_lost(t, &there);
        let missing_path = format!("/assets/{}", missing.name);
        if paths.iter().any(lost) {
            let top = index.folders.entry(String::new()).or_default();
            top.push(missing_path.clone());
            paths.push((missing_path.clone(), missing));
        }
        (index.ids, index.next) = assign(&paths, known, free);
        index.trees = paths.into_iter().collect();
        index.missing = index.ids.get(&missing_path).copied();
        index
    }
    /// By the layers' ids: what AE's defaults of a layer go by, the size of the
    /// comp it is in, its source's id, name and size, what it publishes, and a
    /// camera's zoom; by items' the file, which AE names footage by, and the
    /// order of what a comp publishes.
    fn surroundings(&self) -> HashMap<u32, Vec<Option<String>>> {
        let size = |path: &str| {
            let of = |k| {
                let v = value(self.trees.get(path)?, k)?;
                Some(format!("{v:?}"))
            };
            ["width", "height", "pixel_aspect"].map(of)
        };
        let things = self.trees.iter().filter_map(|(path, t)| {
            let id = *self.ids.get(path)?;
            // `/comps/<comp>/layers/<layer>`; a comp may be called "layers".
            let Some((comp, _)) = path.rsplit_once("/layers/") else {
                let file = string(t, "file:original").map(str::to_owned);
                return Some((id, vec![file, Some(published(t, false))]));
            };
            let source = reference(t, "source").unwrap_or("");
            let zoom = names::encode_names(&["ADBE Camera Options Group", "ADBE Camera Zoom"]);
            let mut of = vec![
                self.ids.get(source).map(u32::to_string),
                self.trees.get(source).map(|s| name(s).to_owned()),
                t.spec.attrs.get(&zoom).map(|a| format!("{a:?}")),
            ];
            of.extend(size(comp));
            of.extend(size(source));
            // The names and the order of what a comp publishes.
            of.push(self.trees.get(source).map(|s| published(s, true)));
            Some((id, of))
        });
        things.collect()
    }
    fn allocate(&mut self) -> Result<u32> {
        if self.next >= i32::MAX as u32 {
            return Err(format_error("AE id space exhausted"));
        }
        let id = self.next;
        self.next += 1;
        Ok(id)
    }
    /// What `write` adds to `out`, the property `name`; a mark of `what` it is
    /// in its place when it cannot be written and the file may have it.
    fn or_mark(
        &self,
        out: &mut Chunks,
        name: &str,
        what: &dyn std::fmt::Debug,
        write: impl FnOnce(&mut Chunks) -> Result<()>,
    ) -> Result<()> {
        let start = out.0.len();
        match write(out) {
            Err(_) if self.marks => {
                out.0.truncate(start);
                out.mark(name, b"tdgp", what);
                Ok(())
            }
            done => done,
        }
    }
    /// The id of what `key` of `t` refers to; 0 for nothing, or for what is
    /// not there any more.
    fn link(&self, t: &PrimTree, key: &str) -> u32 {
        let target = reference(t, key).and_then(|p| self.ids.get(p));
        target.copied().unwrap_or(0)
    }
    /// What a tracker's motion goes to: a layer (its id), or an effect of it
    /// (its number in the layer's effects).
    fn tracker_target(&self, comp: &str, path: &str) -> Option<trackers::Target> {
        if let Some(id) = self.layer_in(comp, path) {
            return Some((id, None));
        }
        let (layer, effect) = path.rsplit_once("/effects/")?;
        let id = self.layer_in(comp, layer)?;
        let (comp, name) = layer.rsplit_once("/layers/")?;
        let comp = self.trees.get(comp)?;
        let tree = children(&comp.children, "layers")
            .iter()
            .find(|l| l.name == name)?;
        let n = children(&tree.children, "effects")
            .iter()
            .position(|e| e.name == effect)?;
        Some((id, Some(n as u32)))
    }
    fn folder(&mut self, path: &str, out: &mut Chunks, depth: u32) -> Result<()> {
        if depth > crate::aep::DEEPEST_FOLDER {
            return Err(format_error("folders nested too deeply"));
        }
        let Some(paths) = self.folders.remove(path) else {
            return Ok(());
        };
        for p in paths {
            let t = self.trees[&p];
            let id = self.ids[&p];
            let mut item = Chunks::default();
            let mut header = [0; 84];
            let ty = if p.starts_with("/folders/") {
                1
            } else if p.starts_with("/comps/") {
                4
            } else {
                7
            };
            header[1] = ty;
            word(&mut header, 16, id);
            header[23] = match ty {
                4 => 32,
                7 => {
                    (u8::from(flag(t, "has_video", true)) << 5)
                        | (u8::from(time(t, "duration", 0.) <= 0.) << 4)
                        | (u8::from(flag(t, "has_audio", false)) << 2)
                }
                _ => 1,
            };
            header[57] = u8::from(comment(t).is_some());
            header[58] = label(t, 0.);
            item.leaf(b"iide", &id.to_le_bytes());
            item.leaf(b"idpc", &[0; 8]);
            item.leaf(b"idta", &header);
            // Footage named after its file has no name of its own in AE.
            let given = ty == 7 && named_after_file(t);
            item.text(if given { "" } else { name(t) });
            item.comment(t);
            match ty {
                1 => {
                    item.number(b"sfdt", 1);
                    let mut sub = Chunks::default();
                    self.folder(&p, &mut sub, depth + 1)?;
                    item.list(b"Sfdr", sub);
                }
                4 => self.comp(&p, t, &mut item)?,
                _ => asset(t, id, self.ocio.as_deref(), &mut item)?,
            }
            // AE does not save a project whose footage items and comps
            // have no guide list.
            if ty != 1 {
                item.list(b"Gide", guides(value(t, "guides")));
            }
            out.list(b"Item", item);
            out.0.extend(item_views(ty.into()));
        }
        Ok(())
    }
    fn comp(&mut self, path: &str, t: &PrimTree, out: &mut Chunks) -> Result<()> {
        let (w, h) = size(t);
        let (rate, factor, clock) = comp_clock(t);
        // A frame at least.
        let duration = time(t, "duration", 0.).max(1. / rate.as_f64());
        let mut data = [0; 204];
        // The resolution: steps across and down (Full: 1, 1).
        let [rx, ry] = match value(t, "ae:resolutionFactor") {
            Some(Value::Vec2(r)) => r.map(|v| v.clamp(1., 99.) as u16),
            _ => [1, 1],
        };
        put(&mut data, 0, rx.to_be_bytes());
        put(&mut data, 2, ry.to_be_bytes());
        clock.pair(&mut data, 4, rate.den * factor);
        clock.pair(&mut data, 12, 0);
        time_pair(&mut data, 20, time(t, "ae:time", 0.), clock.base);
        let start = time(t, "work_area_start", 0.);
        clock.pair(&mut data, 28, clock.ticks(start)?);
        clock.pair(
            &mut data,
            36,
            clock.ticks(start + time(t, "work_area_duration", duration - start))?,
        );
        clock.pair(&mut data, 44, clock.ticks(duration)?);
        if let Some(Value::Color(c)) = value(t, "bg_color") {
            for i in 0..3 {
                data[52 + i] = (c[i] * 255.).round() as u8;
            }
        }
        switches(
            &mut data,
            t,
            &[
                (139, 0, "ae:hideShyLayers", false),
                (139, 3, "motion_blur", false),
                (139, 4, "ae:frameBlending", false),
                (139, 5, "preserve_frame_rate", false),
                (139, 7, "preserve_resolution", false),
            ],
        );
        put(&mut data, 140, w.to_be_bytes());
        put(&mut data, 142, h.to_be_bytes());
        aspect(&mut data, 144, t);
        word(&mut data, 156, (rate.as_f64() * 65536.).round() as u32);
        // The start timecode, in seconds (AE: 0/1 for none).
        let start_timecode = time(t, "display_start_time", 0.);
        if start_timecode == 0. {
            word(&mut data, 168, 1);
        } else {
            time_pair(&mut data, 164, start_timecode, clock.base);
        }
        word(&mut data, 172, number(t, "shutter_angle", 180.) as u32);
        word(&mut data, 176, 360);
        word(
            &mut data,
            180,
            number(t, "shutter_phase", -90.) as i32 as u32,
        );
        word(&mut data, 184, 360);
        word(
            &mut data,
            196,
            number(t, "ae:motionBlurAdaptiveSampleLimit", 128.) as u32,
        );
        word(&mut data, 200, number(t, "motion_blur_samples", 16.) as u32);
        let mut dats = Chunks::default();
        dats.number(b"numS", 0);
        out.list(b"dats", dats);
        out.leaf(b"cdta", &data);
        // Drop-frame timecode.
        out.leaf(b"cdrp", &[u8::from(flag(t, "ae:dropFrame", false))]);
        out.leaf(b"comr", &[0]);
        let layers = children(&t.children, "layers");
        // AE draws 3D models with this one only.
        let drawn_by = match layers.iter().any(|l| self.shows_model(l)) {
            true => Some("advanced_3d"),
            false => string(t, "renderer"),
        };
        out.list(b"PRin", renderer(drawn_by));
        for l in layers {
            let id = self.ids[&format!("{path}/layers/{}", l.name)];
            let zoom = super::default_zoom(w.into(), number(t, "pixel_aspect", 1.));
            let comp = (path, (w, h));
            out.layer(b"Layr", self.layer(l, id, clock, duration, zoom, comp)?);
        }
        let seen_through = default_camera::as_layer(t);
        // Even a 2D comp must have exactly 1 default, 6 side and 3 custom
        // cameras, and a separate marker layer. None are user layers.
        for (i, label) in [
            "Default",
            "Front",
            "Left",
            "Top",
            "Back",
            "Right",
            "Bottom",
            "Custom View 1",
            "Custom View 2",
            "Custom View 3",
            "Markers",
        ]
        .iter()
        .enumerate()
        {
            let mut l = Chunks::default();
            let mut ld = [0; 164];
            word(&mut ld, 0, self.allocate()?);
            word(&mut ld, 8, 1);
            word(&mut ld, 16, 600);
            clock.pair(&mut ld, 20, 0);
            clock.pair(&mut ld, 28, clock.ticks(duration)?);
            word(&mut ld, 108, 1);
            fixed(&mut ld[64..96], label);
            if i == 10 {
                ld[5] = 2;
                ld[39] = 135;
                ld[59] = 1;
                ld[61] = 8;
                ld[99] = 2;
                ld[131] = 4;
            } else {
                ld[38] = match i == 0 && !default_camera::aims(t) {
                    true => 4,
                    // Towards its point of interest.
                    false => 68,
                };
                ld[39] = 1;
                ld[61] = 4;
                ld[131] = 2;
                ld[144] = u8::from((1..=6).contains(&i));
                ld[145] = 1;
                ld[151] = 1;
                double(&mut ld, 152, CAMERA_152);
            }
            l.leaf(b"ldta", &ld);
            l.text(label);
            let mut group = Chunks::group("");
            if i == 10 {
                group.markers(t, clock)?;
            }
            let zoom = super::default_zoom(w.into(), number(t, "pixel_aspect", 1.));
            let kept = (i == 0).then_some(&seen_through);
            let middle = [f64::from(w) / 2., f64::from(h) / 2.];
            group.subgroup(
                "ADBE Transform Group",
                hidden_transform(i, middle, zoom, clock, kept)?,
            );
            if i < 10 {
                let mn = "ADBE Camera Options Group";
                let mut options = Chunks::group("-_0_/-");
                if let Some(kept) = kept {
                    options.attributes(kept, clock, &[mn])?;
                }
                group.subgroup(mn, options);
            }
            l.list(b"tdgp", group.end());
            l.list(b"Gide", guides(None));
            out.layer(
                match i {
                    0 => b"DLay",
                    1..=6 => b"SLay",
                    7..=9 => b"CLay",
                    _ => b"SecL",
                },
                l,
            );
        }
        if let Some(list) = self.essential_list(path, t)? {
            out.list(b"CIF3", list);
        }
        Ok(())
    }

    /// The id of the layer at `path` when it is one of `comp`'s (its path). One
    /// of another comp (the parent or the matte of a layer that was moved out
    /// alone, a copied comp's effects) is none: AE does not open a file that
    /// says so ("cannot find layer ID … in comp").
    fn layer_in(&self, comp: &str, path: &str) -> Option<u32> {
        let inside = path.strip_prefix(comp)?.strip_prefix("/layers/")?;
        self.ids
            .get(path)
            .copied()
            .filter(|_| !inside.contains('/'))
    }
    /// Whether layer `t` shows a 3D model's file.
    fn shows_model(&self, t: &PrimTree) -> bool {
        let source = reference(t, "source").and_then(|p| self.trees.get(p));
        let file = source.and_then(|t| string(t, "file:original"));
        file.is_some_and(|f| is_model(split_path(f).1))
    }

    /// One layer; `zoom`: the comp's default camera zoom; `comp`, `comp_size`:
    /// the comp's path and size.
    fn layer(
        &self,
        t: &PrimTree,
        id: u32,
        clock: Timing,
        duration: f64,
        zoom: f64,
        (comp, comp_size): (&str, (u16, u16)),
    ) -> Result<Chunks> {
        let mut out = Chunks::default();
        let mut ld = [0; 164];
        let kind = string(t, "kind").unwrap_or("solid");
        let source = match (self.link(t, "source"), self.missing) {
            (0, Some(missing)) if needs_source(kind) => missing,
            (id, _) => id,
        };
        // Cameras and lights: no source, no audio or video switches.
        let av = !matches!(kind, "camera" | "light");
        // What a new file cannot have, the one it is from can.
        let mut unknown = Chunks::default();
        let known = check::known_kind(kind);
        let shape = (kind == "mesh").then(|| mesh::number(string(t, "mesh:shape")));
        let extra = t.children.iter().find(|g| check::unknown_content(g));
        let what = if !known {
            Some(format!("layer {} ({kind})", name(t)))
        } else {
            extra.map(|g| format!("group {}", g.name))
        };
        match what {
            Some(_) if self.marks => {
                let content = extra.map_or_else(|| kind.to_owned(), |g| format!("{g:?}"));
                unknown.mark("", b"tdgp", &content);
            }
            Some(what) => return Err(format_error(format!("unsupported {what}"))),
            None => {}
        }
        let timing = Timing {
            start: time(t, "start_time", 0.),
            stretch: number(t, "stretch", 100.),
            ..clock
        };
        word(&mut ld, 0, id);
        if av {
            ld[5] = QUALITIES
                .iter()
                .position(|k| Some(*k) == string(t, "quality"))
                .unwrap_or(2) as u8;
        }
        let div = if timing.stretch == 100. { 1 } else { 100000 };
        word(
            &mut ld,
            8,
            (timing.stretch * f64::from(div) / 100.).round() as i32 as u32,
        );
        word(&mut ld, 108, div);
        // As exact fractions, as AE keeps them: a source's length need not
        // fall on the comp's ticks (ten frames at 29.97 are 1000/2997 s).
        let local = |seconds: f64| (seconds - timing.start) * 100. / timing.stretch;
        time_pair(&mut ld, 12, timing.start, clock.base);
        time_pair(&mut ld, 20, local(time(t, "in_point", 0.)), clock.base);
        time_pair(
            &mut ld,
            28,
            local(time(t, "out_point", duration)),
            clock.base,
        );
        ld[38] = if kind == "null" { 128 } else { 0 };
        if string(t, "ae:autoOrient") == Some(LETTERS_ORIENT) {
            ld[37] |= 16;
        }
        match string(t, "auto_orient") {
            Some("along_path") => ld[38] |= 1,
            // Towards the camera; a camera or light: its point of interest.
            Some("towards_point_of_interest") => ld[38] |= if av { 32 } else { 64 },
            _ => {}
        }
        if !av {
            // In 3D, as every camera and light of AE's.
            ld[38] |= 4;
        }
        if av {
            ld[37] |= 1;
            switches(
                &mut ld,
                t,
                &[
                    (37, 1, "guide", false),
                    (38, 1, "adjustment_layer", kind == "adjustment"),
                    (38, 2, "three_d", false),
                    (37, 3, "text:per_char_3d", false),
                    (37, 5, "environment_layer", false),
                    (38, 3, "solo", false),
                    (39, 0, "enabled", true),
                    (39, 1, "audio_enabled", true),
                    (39, 2, "ae:effectsActive", true),
                    (39, 3, "motion_blur", false),
                    (39, 5, "locked", false),
                    (39, 6, "shy", false),
                    (39, 7, "collapse_transformation", false),
                    (103, 0, "ae:preserveTransparency", false),
                ],
            );
            if string(t, "sampling") == Some("bicubic") {
                ld[37] |= 0x40;
            }
            // Frame blending on, and Pixel Motion rather than Frame Mix.
            match string(t, "ae:frameBlendingType") {
                Some("frame_mix") => ld[39] |= 0x10,
                Some("pixel_motion") => {
                    ld[39] |= 0x10;
                    ld[37] |= 4;
                }
                _ => {}
            }
            word(&mut ld, 40, source);
            ld[59] = 1;
            // Dancing Dissolve: Dissolve with a flag of its own.
            let blend = match string(t, "blend_mode") {
                Some("dancing_dissolve") => {
                    ld[103] |= 2;
                    Some("dissolve")
                }
                other => other,
            };
            ld[99] = BLEND_MODES
                .iter()
                .find(|(_, k)| Some(*k) == blend)
                .map_or(2, |x| x.0);
            ld[107] = TRACK_MATTES
                .iter()
                .position(|k| Some(*k) == string(t, "track_matte"))
                .unwrap_or(0) as u8;
        } else {
            // Always 3D; AE has only the video, solo, lock and shy switches, and a
            // light the one that keeps it to the layers below.
            if kind == "light" && flag(t, "adjustment_layer", false) {
                ld[38] |= 2;
            }
            ld[38] |= 4;
            switches(
                &mut ld,
                t,
                &[
                    (38, 3, "solo", false),
                    (39, 0, "enabled", true),
                    (39, 5, "locked", false),
                    (39, 6, "shy", false),
                ],
            );
            // A light's source is none or, of an environment light, the layer
            // with its picture; a camera's 0.
            let picture = reference(t, "light:source").and_then(|p| self.layer_in(comp, p));
            word(
                &mut ld,
                40,
                match kind {
                    "light" => picture.unwrap_or(u32::MAX),
                    _ => 0,
                },
            );
        }
        ld[60] = u8::from(comment(t).is_some());
        ld[61] = label(
            t,
            match kind {
                "camera" => 4.,
                "light" => 6.,
                "mesh" => 9.,
                _ => 1.,
            },
        );
        // A layer named after its source has no name of its own in AE (it
        // shows the source's, as a sequence's `frame_[0010-0019].png`).
        let own_name = match reference(t, "source").and_then(|p| self.trees.get(p)) {
            Some(src) if name(src) == name(t) && !flag(t, "ae:isNameSet", false) => "",
            _ => name(t),
        };
        fixed(&mut ld[64..96], own_name);
        ld[131] = match kind {
            "light" => 1,
            "camera" => 2,
            "text" => 3,
            "shape" => 4,
            "mesh" => 7,
            // (Without it AE shows a model as a flat picture.)
            "footage" if self.shows_model(t) => 5,
            _ => 0,
        };
        if always_continuous(&ld) {
            ld[39] |= 0x80;
        }
        if let Some(shape) = shape {
            ld[139] = shape as u8;
        }
        if kind == "light" {
            ld[139] = LIGHT_TYPES
                .iter()
                .position(|k| Some(*k) == string(t, "light:type"))
                .unwrap_or(0) as u8;
        }
        if kind == "camera" {
            // As AE writes every camera (its views' too).
            ld[151] = 1;
            double(&mut ld, 152, CAMERA_152);
        }
        for (at, link) in [(132, "parent"), (160, "track_matte_layer")] {
            let layer = reference(t, link).and_then(|p| self.layer_in(comp, p));
            word(&mut ld, at, layer.unwrap_or(0));
        }
        out.leaf(b"ldta", &ld);
        out.text(own_name);
        let mut root = Chunks::group("");
        let mut transform = Chunks::group("-_0_/-");
        let (w, h) = match reference(t, "source") {
            Some(_) if kind == "audio" => (1, 1),
            Some(p) => self.trees.get(p).map_or((1, 1), |t| size(t)),
            None => (1, 1),
        };
        self.or_mark(
            &mut root,
            "ADBE Marker",
            &children(&t.children, "markers"),
            |root| root.markers(t, timing),
        )?;
        // Time Remapping, when on (AE keeps it hidden on every layer).
        let remap = names::encode_names(&["ADBE Time Remapping"]);
        if flag(t, "time_remap_enabled", false)
            && let Some(a) = t.spec.attrs.get(&remap)
        {
            root.property("ADBE Time Remapping", a, timing, [1.; 3])?;
        }
        self.or_mark(
            &mut root,
            "ADBE Mask Parade",
            &children(&t.children, "masks"),
            |root| root.masks(t, timing, [w.into(), h.into()]),
        )?;
        self.or_mark(
            &mut root,
            "ADBE MTrackers",
            &children(&t.children, trackers::FOLDER),
            |root| root.trackers(t, timing, id, &|p| self.tracker_target(comp, p)),
        )?;
        // Effects' points are a fraction of the source's size (the comp's
        // for text, shapes and collapsed layers).
        let collapsed = flag(t, "collapse_transformation", false);
        let sourced = kind != "audio" && !bae_model::effect::effects_in_comp_space(kind, collapsed);
        let fx_size = match reference(t, "source").filter(|_| sourced) {
            Some(p) => self.trees.get(p).map_or((1, 1), |t| size(t)),
            _ => comp_size,
        };
        let attrs = |prefix: &str| -> Vec<_> {
            let of = |(k, _): &(&bae_model::AttrName, _)| k.starts_with(prefix);
            t.spec.attrs.iter().filter(of).collect()
        };
        // Layers by their id.
        let layer_id = |p: &str| self.layer_in(comp, p);
        root.effects(
            t,
            timing,
            id,
            (
                [
                    f64::from(fx_size.0),
                    f64::from(fx_size.1),
                    f64::from(fx_size.1),
                ],
                sourced,
            ),
            &layer_id,
            self.defs,
            (self.marks, self.defaults),
        )?;
        if kind == "shape" {
            self.or_mark(
                &mut root,
                "ADBE Root Vectors Group",
                &children(&t.children, "contents"),
                |root| root.vectors(t, timing, true),
            )?;
        }
        if kind == "text" {
            self.or_mark(
                &mut root,
                "ADBE Text Properties",
                &(attrs("ae:ADBE_Text_"), children(&t.children, "animators")),
                |root| root.text_layer(t, timing, id),
            )?;
        }
        for &mn in TRANSFORM {
            let key = names::encode_names(&["ADBE Transform Group", mn]);
            let Some(a) = t.spec.attrs.get(&key) else {
                continue;
            };
            let separate = flag(t, "transform:separate_dimensions", false);
            // Position's parts are written even when not separated (AE
            // writes them, zero): without them the reader takes the layer's
            // default position for them. A 2D layer has no third dimension.
            if av
                && !flag(t, "three_d", false)
                && matches!(
                    mn,
                    "ADBE Rotate X" | "ADBE Rotate Y" | "ADBE Orientation" | "ADBE Position_2"
                )
            {
                continue;
            }
            // An audio layer's anchor point is a fraction of no picture:
            // AE's default (its middle) whatever BAE holds.
            let middle;
            let a = if kind == "audio" && mn == "ADBE Anchor Point" && a.keyframes.is_empty() {
                middle = AttrSpec::with_value(Value::Vec3([0.5, 0.5, 0.]));
                &middle
            } else {
                a
            };
            let units = match mn {
                "ADBE Anchor Point" => [f64::from(w), f64::from(h), f64::from(h)],
                "ADBE Scale" | "ADBE Opacity" => [100.; 3],
                _ => [1.; 3],
            };
            if mn == "ADBE Orientation" {
                transform.orientation(a, timing)?;
            } else if separate && mn == "ADBE Position" {
                let start = transform.0.len();
                transform.position(a, timing)?;
                if timing.preset {
                    transform.hide(start);
                }
            } else {
                let start = transform.0.len();
                transform.property(mn, a, timing, units)?;
                if timing.preset && !separate && mn.starts_with("ADBE Position_") {
                    transform.hide(start);
                }
                if streams::unlinked(t, &key) {
                    transform.unlink(start);
                }
            }
        }
        root.match_name("ADBE Transform Group");
        root.list(b"tdgp", transform.end());
        // AE keeps Layer Styles after Transform on every layer with an image
        // (hidden when the layer has no styles).
        if layer_styles::has_group(kind) {
            let aspect = f64::from(fx_size.0) / f64::from(fx_size.1);
            let of_psd = self.defs.is_of_psd(t);
            let styles = (layer_styles::of(t), attrs("ae:ADBE_Layer_Styles"), of_psd);
            self.or_mark(&mut root, "ADBE Layer Styles", &styles, |root| {
                root.layer_styles(t, timing, aspect, of_psd)
            })?;
        }
        let mut groups = OPTION_GROUPS.to_vec();
        if let Some(shape) = shape {
            groups.push(mesh::COMPOSITING);
            groups.extend(mesh::groups(shape));
            root.materials(t, timing)?;
        }
        for mn in groups {
            let prefix = |k: &bae_model::AttrName| {
                names::decode(k).is_some_and(|p| p.len() > 1 && p[0].match_name == mn)
            };
            if t.spec.attrs.keys().any(prefix) {
                let mut group = Chunks::group("-_0_/-");
                if mn == "ADBE Camera Options Group" {
                    group.attributes(&camera_defaults_left_out(t, zoom), timing, &[mn])?;
                } else {
                    group.attributes(t, timing, &[mn])?;
                }
                root.subgroup(mn, group);
            }
        }
        self.or_mark(
            &mut root,
            "ADBE Layer Overrides",
            &attrs("essential:"),
            |root| self.overrides(t, timing, id, root),
        )?;
        root.0.extend(unknown.0);
        out.list(b"tdgp", root.end());
        out.list(b"Gide", guides(value(t, "ae:guides")));
        if self.shows_model(t) {
            // Which of the file's animations plays (0: none), and whether the
            // file is an FBX.
            let mut animation = [0; 256];
            let number = number(t, super::MODEL_ANIMATION, 0.) as u32;
            animation[..4].copy_from_slice(&number.to_le_bytes());
            out.leaf(b"mdla", &animation);
            let source = reference(t, "source").and_then(|p| self.trees.get(p));
            let file = source
                .and_then(|t| string(t, "file:original"))
                .unwrap_or("");
            let fbx = extension(split_path(file).1).is_some_and(|e| e.eq_ignore_ascii_case("fbx"));
            out.leaf(b"mdlv", &[u8::from(fbx), 0, 0, 0, 0, 0, 0, 0]);
        }
        out.comment(t);
        Ok(out)
    }
}

/// The frame rate of comp `t`, how many ticks a frame is of its
/// denominator, and its clock.
fn comp_clock(t: &PrimTree) -> (FrameRate, u32, Timing) {
    let rate = match value(t, "frame_rate") {
        Some(Value::FrameRate(r)) => *r,
        _ => FrameRate::FPS_30,
    };
    // AE 26 takes compositions of 1–999 fps (AE CS6 stopped at 99).
    let rate = match rate.as_f64() {
        fps if fps < 1. => FrameRate::from_fps(1.),
        fps if fps > 999. => FrameRate::from_fps(999.),
        _ => rate,
    };
    let factor = (32000 / rate.num).clamp(1, 1024);
    let clock = Timing {
        base: rate.num * factor,
        start: 0.,
        stretch: 100.,
        preset: false,
    };
    (rate, factor, clock)
}

/// A layer as an `.aep` has it, for a preset of parts of it.
pub(super) struct Alone {
    /// What is in its `Layr`.
    pub(super) chunks: Vec<u8>,
    /// Ticks in a second, frames in a second (16.16).
    pub(super) base: u32,
    pub(super) rate: u32,
    /// The size of its source (a pixel without one) and of what its effects
    /// work on; the pixel aspect ratios of these and of the comp.
    pub(super) source: (u16, u16),
    pub(super) size: (u16, u16),
    pub(super) aspects: [f64; 2],
}

/// The layer `layer` of the comp `comp` (their paths in `doc`), with every
/// effect parameter.
pub(super) fn alone(
    doc: &Interchange,
    comp: &str,
    layer: &str,
    defs: &dyn EffectDefs,
) -> Result<Alone> {
    let doc = &*param_names::numbered(doc, defs);
    let defs = Definitions::new(doc, defs);
    let missing = missing_footage();
    let mut index = Index::new(doc, &defs, &missing, &HashMap::new(), 1);
    index.defaults = true;
    let not_there = || format_error(format!("no layer {layer}"));
    let (c, l) = (index.trees.get(comp), index.trees.get(layer));
    let (c, l) = c.copied().zip(l.copied()).ok_or_else(not_there)?;
    let id = *index.ids.get(layer).ok_or_else(not_there)?;
    let (rate, _, clock) = comp_clock(c);
    let clock = Timing {
        preset: true,
        ..clock
    };
    let duration = time(c, "duration", 0.).max(1. / rate.as_f64());
    let aspect = |t: &PrimTree| number(t, "pixel_aspect", 1.);
    let comp_size = size(c);
    let zoom = super::default_zoom(comp_size.0.into(), aspect(c));
    let source = reference(l, "source").and_then(|p| index.trees.get(p).copied());
    let source = source.filter(|_| string(l, "kind") != Some("audio"));
    let sourced = !bae_model::effect::effects_in_comp_space(
        string(l, "kind").unwrap_or("solid"),
        flag(l, "collapse_transformation", false),
    );
    Ok(Alone {
        chunks: index
            .layer(l, id, clock, duration, zoom, (comp, comp_size))?
            .0,
        base: clock.base,
        rate: (rate.as_f64() * 65536.).round() as u32,
        source: source.map_or((1, 1), size),
        size: source.filter(|_| sourced).map_or(comp_size, size),
        aspects: [source.map_or(1., aspect), aspect(c)],
    })
}

/// What comp `t` publishes, in order, with the names if `named` (a comment is
/// its text, which AE keeps apart from its name).
fn published(t: &PrimTree, named: bool) -> String {
    fn list(entries: &[PrimTree], named: bool, out: &mut String) {
        for e in entries {
            let property = e.spec.prim_type.as_ref();
            let property = property.is_some_and(|t| t.as_str() == "EssentialProperty");
            out.push_str(&e.name);
            if named && property {
                out.push_str(name(e));
            }
            out.push('(');
            list(&e.children, named, out);
            out.push(')');
        }
    }
    let mut out = String::new();
    list(children(&t.children, "essential"), named, &mut out);
    out
}

/// The label's number: AE has 16, and does not open a file with another.
fn label(t: &PrimTree, default: f64) -> u8 {
    number(t, "label", default).clamp(0., 16.) as u8
}

/// Whether a layer of `kind` shows a footage item or a comp.
fn needs_source(kind: &str) -> bool {
    matches!(
        kind,
        "solid" | "footage" | "audio" | "null" | "adjustment" | "pre_comp"
    )
}

/// The item for layers whose source is not there: AE's placeholder.
fn missing_footage() -> PrimTree {
    let mut spec = bae_model::PrimSpec::def(PrimType::ASSET);
    let mut set = |k: &str, v| {
        spec.attrs
            .insert(k.to_owned().into(), AttrSpec::with_value(v))
    };
    set("name", Value::String("Missing".into()));
    set("kind", Value::Enum("placeholder".into()));
    PrimTree {
        name: "BAE_missing_footage".into(),
        spec,
        children: Vec::new(),
    }
}

/// The guide list (`Gide`), as AE writes one in every footage item,
/// comp and layer: without them AE opens a project but does not save it
/// (`Project.save` answers false).
fn guides(guides: Option<&Value>) -> Chunks {
    let mut g = Chunks::default();
    g.leaf(b"gdta", &[0; 8]);
    g.records(16, 2, &settings::guide_records(guides));
    g
}

/// The Transform group of hidden layer `i` of a comp (`center`: the comp's;
/// `zoom`: its default camera zoom), as AE writes it: the default camera
/// (0), the six side views (1–6: 5000 pixels out, front, left, top, back,
/// right, bottom), the three custom views (7–9: a default zoom out, up and
/// to the left, centre and right), the marker layer (10). Without it AE
/// does not save the project. `kept`: what the layer has of its own.
fn hidden_transform(
    i: usize,
    center: [f64; 2],
    zoom: f64,
    timing: Timing,
    kept: Option<&PrimTree>,
) -> Result<Chunks> {
    let [x, y] = center;
    let number = |v: f64| AttrSpec::with_value(Value::Float(v));
    let point = |v: [f64; 3]| AttrSpec::with_value(Value::Vec3(v));
    let mut props: Vec<(&str, AttrSpec)> = Vec::new();
    if i < 10 {
        props.push(("ADBE Anchor Point", point([x, y, 0.])));
        let position = match i {
            1 => Some([x, y, -5000.]),
            2 => Some([x - 5000., y, 0.]),
            3 => Some([x, y - 5000., 0.]),
            4 => Some([x, y, 5000.]),
            5 => Some([x + 5000., y, 0.]),
            6 => Some([x, y + 5000., 0.]),
            7 => Some([x - zoom, y - zoom, -zoom]),
            8 => Some([x, y - zoom, -zoom]),
            9 => Some([x + zoom, y - zoom, -zoom]),
            _ => None,
        };
        if let Some(p) = position {
            props.push(("ADBE Position", point(p)));
        }
        for mn in ["ADBE Position_0", "ADBE Position_1", "ADBE Position_2"] {
            props.push((mn, number(0.)));
        }
        if !(1..=6).contains(&i) {
            props.push(("ADBE Scale", point([100.; 3])));
        }
        props.push(("ADBE Rotate Z", number(0.)));
        props.push(("ADBE Opacity", number(100.)));
    } else {
        props.push(("ADBE Position_0", number(0.)));
        props.push(("ADBE Position_1", number(0.)));
        props.push(("ADBE Orientation", point([0.; 3])));
        props.push(("ADBE Rotate X", number(0.)));
        props.push(("ADBE Rotate Y", number(0.)));
    }
    props.push(("ADBE Envir Appear in Reflect", number(1.)));
    for (at, mn) in TRANSFORM.iter().enumerate() {
        let key = names::encode_names(&["ADBE Transform Group", mn]);
        let Some(a) = kept.and_then(|t| t.spec.attrs.get(&key)) else {
            continue;
        };
        let before = |known: &str| TRANSFORM.iter().take(at).any(|mn| *mn == known);
        match props.iter().position(|(known, _)| known == mn) {
            Some(i) => props[i].1 = a.clone(),
            None => {
                let place = props.iter().rposition(|(known, _)| before(known));
                props.insert(place.map_or(0, |i| i + 1), (*mn, a.clone()));
            }
        }
    }
    let mut transform = Chunks::group("-_0_/-");
    for (mn, a) in &props {
        if *mn == "ADBE Orientation" {
            transform.orientation(a, timing)?;
        } else {
            let units = if matches!(*mn, "ADBE Scale" | "ADBE Opacity") {
                [100.; 3]
            } else {
                [1.; 3]
            };
            transform.property(mn, a, timing, units)?;
        }
    }
    Ok(transform)
}
/// `t` without the camera options at AE's defaults for the comp (its
/// zoom and focus distance, the aperture). AE leaves them out of its files
/// and takes its own exact default for them (a written value it shows as
/// changed).
fn camera_defaults_left_out(t: &PrimTree, zoom: f64) -> PrimTree {
    let mut t = t.clone();
    for (mn, default) in [
        ("ADBE Camera Zoom", zoom),
        ("ADBE Camera Focus Distance", zoom),
        ("ADBE Camera Aperture", super::DEFAULT_APERTURE),
    ] {
        let key = names::encode_names(&["ADBE Camera Options Group", mn]);
        let at_default = t.spec.attrs.get(&key).is_some_and(|a| {
            a.keyframes.is_empty()
                && a.expression.is_none()
                && a.value
                    .as_ref()
                    .and_then(Value::as_f64)
                    .is_some_and(|v| (v - default).abs() <= 1e-6 * default)
        });
        if at_default {
            t.spec.attrs.remove(&key);
        }
    }
    t
}

/// A comp's 3D renderer (`PRin`): its match name, its name, and the
/// settings AE 26.2.1 writes for a new comp with it (`prda`).
fn renderer(token: Option<&str>) -> Chunks {
    const CALDER: [u8; 52] = [
        0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 8, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0,
        0x80, 0x3f, 0, 0, 0x80, 0x3f, 0, 0, 0x80, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    const ERNST: [u8; 20] = [
        0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0x19, 0, 0, 0, 1, 0, 0, 0, 0,
    ];
    const ESCHER: [u8; 12] = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    let (mn, name, settings): (&str, &str, &[u8]) = match token {
        Some("advanced_3d") => ("ADBE Calder", "Advanced 3D", &CALDER),
        Some("cinema_4d") => ("ADBE Ernst", "Cinema 4D", &ERNST),
        // Classic 3D.
        _ => ("ADBE Escher", "Classic 3D", &ESCHER),
    };
    let mut prin = [0; 104];
    fixed(&mut prin[4..52], mn);
    fixed(&mut prin[52..100], name);
    prin[103] = 1;
    let mut out = Chunks::default();
    out.leaf(b"prin", &prin);
    out.leaf(b"prda", settings);
    out
}

pub(super) fn classic_3d() -> Chunks {
    renderer(None)
}

// WAV import needs the source sample rate. The interchange stores duration
// but not the rate, so read the format chunk without decoding any samples.
fn wave_format(path: &str) -> Result<(u32, u16)> {
    use std::io::{Read, Seek};
    let read = || -> std::io::Result<(u32, u16)> {
        let mut file = std::fs::File::open(path)?;
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
        }
        loop {
            let mut tag = [0; 4];
            let mut size = [0; 4];
            file.read_exact(&mut tag)?;
            file.read_exact(&mut size)?;
            let len = u32::from_le_bytes(size);
            if &tag == b"fmt " {
                if len < 16 {
                    return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                }
                let mut fmt = [0; 16];
                file.read_exact(&mut fmt)?;
                let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
                let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                if channels == 0 || rate == 0 {
                    return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                }
                return Ok((rate, channels));
            }
            file.seek_relative(i64::from(len) + i64::from(len & 1))?;
        }
    };
    read().map_err(|source| Error::Io {
        path: path.into(),
        source,
    })
}

/// Whether AE's record of a file named `file` says if it has alpha: an image or a movie
/// of a kind that may have none.
pub(super) fn may_be_opaque(file: &str) -> bool {
    let ext = extension(file).unwrap_or("").to_ascii_lowercase();
    Importer::of(&ext).is_some_and(|i| i.alpha == 3)
}

/// Whether a file named `file` is a 3D model to AE.
pub(crate) fn is_model(file: &str) -> bool {
    let ext = extension(file).unwrap_or("").to_ascii_lowercase();
    Importer::of(&ext).is_some_and(|i| i.code == *b"LDOM")
}

/// Whether AE takes a file named `file` for premultiplied at first.
pub(super) fn premultiplied(file: &str) -> bool {
    let ext = extension(file).unwrap_or("").to_ascii_lowercase();
    Importer::of(&ext).is_some_and(|i| i.alpha == 1)
}

/// How AE 26.2.1 (macOS) imports a file, by its extension: its importer's
/// code (`sspc` byte 22, `opti` 0), the options record (`opti`) it writes,
/// and the bit depth and alpha bytes of `sspc` (63, 73). AE reads the
/// file's own header again when it opens the project.
#[derive(Clone, Copy)]
struct Importer {
    code: [u8; 4],
    /// The generic 58-byte options: container, creator and format codes.
    generic: Option<([u8; 4], [u8; 4], [u8; 4])>,
    /// Otherwise the size and version of its own record.
    record: (u32, u16),
    depth: u8,
    alpha: u8,
    movie: bool,
    audio: bool,
}

impl Importer {
    /// The importer of asset `t`, the file named `file_name`. AE has none for
    /// some formats BAE reads (WebM, FLAC): one of what the file holds, a
    /// movie, sound or a still; AE then shows the footage as missing.
    fn of_asset(t: &PrimTree, file_name: &str) -> Self {
        let ext = extension(file_name).unwrap_or("").to_ascii_lowercase();
        let holds = if !flag(t, "has_video", true) {
            "wav"
        } else if time(t, "duration", 0.) > 0. && string(t, "kind") != Some("sequence") {
            "mov"
        } else {
            "bmp"
        };
        Self::of(&ext)
            .or_else(|| Self::of(holds))
            .expect("in the table")
    }

    /// The importer of files named `.extension`, measured by importing one
    /// of each into AE 26.2.1.
    fn of(extension: &str) -> Option<Self> {
        const NONE: [u8; 4] = [255; 4];
        let generic = |code, container, creator, format, depth, alpha| Importer {
            code,
            generic: Some((container, creator, format)),
            record: (58, 5),
            depth,
            alpha,
            movie: false,
            audio: false,
        };
        let own = |code, size, version, depth, alpha| Importer {
            code,
            generic: None,
            record: (size, version),
            depth,
            alpha,
            movie: false,
            audio: false,
        };
        // The codec inside is read from the file.
        let media = |code, container| Importer {
            movie: true,
            audio: true,
            ..generic(code, container, NONE, [0; 4], 24, 3)
        };
        let data = |code| generic(code, *b"bvh\0", NONE, [0; 4], 0, 3);
        Some(match extension {
            "png" => own(*b"png!", 322, 1, 64, 3),
            "jpg" | "jpeg" => generic(*b"ZPEG", *b"JPEG", NONE, *b"jpeg", 24, 3),
            "jpe" | "jfif" => generic(*b"ZPEG", *b"GEPJ", NONE, *b"jpeg", 24, 3),
            "tif" | "tiff" => own(*b"TIF ", 602, 0x0109, 24, 3),
            "psd" | "psb" => own(*b"8BPS", 602, 0x0109, 24, 3),
            "exr" | "sxr" | "mxr" => own(*b"oEXR", 9750, 1, 128, 1),
            "tga" | "vda" | "icb" | "vst" => own(*b"TPIC", 30, 0x2e, 24, 3),
            "sgi" | "bw" | "rgb" => own(*b"SGI ", 30, 0x2e, 24, 3),
            "hdr" | "rgbe" | "xyze" => own(*b"RHDR", 30, 0x2e, 96, 3),
            "dpx" | "cin" => own(*b"sDPX", 48, 3, 24, 3),
            // Vector footage (Illustrator files are PDF inside).
            "pdf" | "ai" | "eps" => own(*b"TEXT", 596, 8, 32, 0),
            "svg" => own(*b"\0SVG", 10, 1, 32, 0),
            "gif" => generic(*b"IMIO", *b" fig", NONE, *b"UNKN", 32, 0),
            "bmp" | "dib" | "rle" => generic(*b"IMIO", *b" PMB", *b"MIB8", *b"UNKN", 32, 0),
            "heic" | "heif" => generic(*b"AIDE", [1, 0, 0, 0], NONE, *b"UNKN", 24, 3),
            "webp" => generic(*b"AIDE", *b"CIEH", NONE, *b"UNKN", 24, 3),
            "mov" | "mp4" | "m4v" | "3gp" | "m4a" => media(*b"MOoV", *b"VooM"),
            "avi" => media(*b"AVI ", *b" IVA"),
            "mkv" => media(*b"MKV ", *b" IVA"),
            "mxf" => media(*b"MXFF", *b"FFXM"),
            "mpg" | "mpeg" | "mpe" | "m1v" | "m2v" | "mpv" | "m2p" | "vob" | "ts" | "m2t"
            | "mts" | "m2ts" | "avc" | "264" | "f4v" | "aac" | "ac3" | "mp2" | "mpa" => {
                media(*b"MPEG", *b"GEPM")
            }
            "mp3" => media(*b"MP3A", *b"GEPM"),
            "wav" | "bwf" => media(*b"WAVE", *b"EVAW"),
            "aif" | "aiff" => media(*b"AIFC", *b"FFIA"),
            // 3D models: AE keeps no options of theirs.
            "obj" | "glb" | "gltf" | "fbx" => Importer {
                movie: true,
                ..own(*b"LDOM", 0, 0, 32, 0)
            },
            "json" => data(*b"nosj"),
            "csv" => data(*b"\0vsc"),
            "tsv" => data(*b"\0vst"),
            _ => return None,
        })
    }

    fn generic(&self) -> bool {
        self.generic.is_some()
    }

    /// The options record, as AE writes it for a new import of the file.
    fn options(&self, w: u16, h: u16, file_name: &str, name: &str) -> Vec<u8> {
        let (size, version) = self.record;
        let mut opt = vec![0; size as usize];
        if opt.is_empty() {
            return opt;
        }
        put(&mut opt, 0, self.code);
        put(&mut opt, 4, version.to_be_bytes());
        word(&mut opt, 6, size);
        if let Some((container, creator, format)) = self.generic {
            put(&mut opt, 30, container);
            put(&mut opt, 34, creator);
            put(&mut opt, 38, format);
            opt[42] = u8::from(w > 0);
            opt[46] = 1;
        }
        match &self.code {
            b"png!" => {
                opt[10] = 1;
                opt[17] = 1;
                word(&mut opt, 18, w.into());
                word(&mut opt, 22, h.into());
                opt[29] = 16;
                opt[37] = 6;
                opt[49] = 4;
                opt[52] = 10;
                fixed(
                    &mut opt[58..],
                    if file_name.is_empty() {
                        name
                    } else {
                        file_name
                    },
                );
            }
            b"oEXR" => {
                opt[10] = 1;
                opt[14] = 3;
                opt[16] = 1;
                opt[18] = 4;
                opt[46] = 4;
            }
            b"TPIC" => opt[10] = 5,
            b"SGI " => opt[10] = 3,
            b"RHDR" => opt[10] = 2,
            // The Cineon Converter as AE starts it, 10 bits.
            b"sDPX" => {
                put(&mut opt, 16, 1023u16.to_be_bytes());
                double(&mut opt, 26, 1.);
                double(&mut opt, 34, 1.);
                opt[45] = 1;
                opt[46] = 10;
            }
            // A PSD: the whole file, merged (a layer's index replaces -1,
            // `psd_layer`); with 0, AE shows only the bottom layer.
            b"8BPS" => opt[14..18].fill(255),
            b"TEXT" => {
                // The page's size, twice.
                put(&mut opt, 24, w.to_be_bytes());
                put(&mut opt, 28, h.to_be_bytes());
                opt[40..44].fill(255);
                opt[60] = 1;
                word(&mut opt, 582, h.into());
                word(&mut opt, 586, w.into());
            }
            _ => {}
        }
        opt
    }
}

/// How long footage is that BAE never saw the file of: as long as AE has any.
const UNKNOWN_LENGTH: f64 = 10_800.;

/// A footage item's length in seconds.
fn length_of(t: &PrimTree) -> f64 {
    let duration = time(t, "duration", 0.);
    if duration > 0. {
        duration
    } else {
        UNKNOWN_LENGTH
    }
}

/// A footage item's timing as AE keeps it: its length in frames (times the
/// rate's denominator) and its rate — numerator and denominator (29.97 is
/// 2997/100), 16.16 fixed point, and frames per second.
fn timing_of(t: &PrimTree) -> (u32, (u32, u32, u32, f64)) {
    let rate = settings::file_rate(t)
        .filter(|r| (1.0..=65535.).contains(&r.as_f64()))
        .unwrap_or(FrameRate::from_fps(30.));
    let fps = rate.as_f64();
    let duration = length_of(t);
    // AE's decimal rates: 30000/1001 is 2997/100, 24000/1001 is 2997/125.
    let (num, den) = if rate.den == 1 {
        (rate.num, 1)
    } else if (fps * 100. - (fps * 100.).round()).abs() < 0.02 {
        ((fps * 100.).round() as u32, 100)
    } else {
        let n = (fps * 1000.).round() as u32;
        let (mut a, mut b) = (n, 1000);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        (n / a, 1000 / a)
    };
    let frames = (duration * fps).round() as u32;
    (
        frames.saturating_mul(den),
        (num, den, (fps * 65536.).round() as u32, fps),
    )
}

/// A file path's folder and file name. Split at `/` and `\` on every
/// system, so the file is written the same wherever BAE runs (on macOS
/// `Path` takes `C:\clips\a.mov` for one name).
fn split_path(path: &str) -> (Option<&str>, &str) {
    let Some(at) = path.rfind(['/', '\\']) else {
        return (None, path);
    };
    // The root keeps its separator (`/`, `C:\`).
    let folder = if at == 0 || path[..at].ends_with(':') {
        &path[..=at]
    } else {
        &path[..at]
    };
    (Some(folder), &path[at + 1..])
}

/// A file name's extension, as `Path::extension` takes it (none for
/// `.hidden`).
fn extension(file_name: &str) -> Option<&str> {
    file_name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, ext)| ext)
}

/// A sequence's pattern from its first frame's file name (`frame_0010.png`:
/// `frame_####.png`).
fn numbered(file_name: &str) -> String {
    let stem_end = file_name.rfind('.').unwrap_or(file_name.len());
    // After the last character that is not a digit, whatever its length
    // (`镜头0010.png`).
    let digits_start = file_name[..stem_end]
        .char_indices()
        .rev()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(0, |(i, c)| i + c.len_utf8());
    format!(
        "{}{}{}",
        &file_name[..digits_start],
        "#".repeat(stem_end - digits_start),
        &file_name[stem_end..]
    )
}

fn word_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}

/// One layer of a PSD file as AE keeps it (AE 26.2.1, tests/aep/t29).
#[derive(Clone)]
struct PsdLayer {
    /// The layer's index among the file's layer records, bottom first (a
    /// group's two records count), as BAE's `LayerKey::Index` and AE's.
    index: u32,
    /// Photoshop's id of the layer (`lyid`), when BAE keys it by that.
    id: Option<u32>,
    /// Its name: AE finds the layer by the index and the name.
    name: String,
    /// The canvas's size; else the layer's own (cropped).
    canvas: bool,
}

/// For a PSD layer that cannot be found (the file is missing, or the layer
/// gone): AE goes by the name when the index is wrong.
use bae_model::psd::NO_LAYER;

/// The layer of the PSD at `path` an asset is (`bae_model::psd`), with its
/// name as the file has it now (else as BAE kept it). One BAE keys by
/// Photoshop's id is looked up in the file for its index. `None` for what AE
/// does not open as a PSD.
fn psd_layer(t: &PrimTree, path: &str) -> Option<PsdLayer> {
    let Some(Value::Int(key)) = value(t, bae_model::psd::LayerImage::KEY) else {
        return None;
    };
    if &Importer::of_asset(t, split_path(path).1).code != b"8BPS" {
        return None;
    }
    let canvas = flag(t, bae_model::psd::LayerImage::CANVAS, false);
    let layers = psd_layers(path);
    let (index, id) = match u32::try_from(*key) {
        Ok(id) => {
            let at = |l: &PsdLayers| l.iter().position(|(i, _)| *i == Some(id));
            let index = layers.as_ref().and_then(at);
            (index.map_or(NO_LAYER, |i| i as u32), Some(id))
        }
        Err(_) => (u32::try_from(!*key).unwrap_or(NO_LAYER), None),
    };
    let name = layers
        .and_then(|l| l.get(index as usize).map(|(_, n)| n.clone()))
        .or_else(|| string(t, "psd:layer_name").map(str::to_owned))
        .unwrap_or_default();
    Some(PsdLayer {
        index,
        id,
        name,
        canvas,
    })
}

/// A PSD's layer records in order: Photoshop's id and the name.
type PsdLayers = std::rc::Rc<Vec<(Option<u32>, String)>>;

/// The PSD at `path`'s layer records in order: Photoshop's id and the
/// name. `None` when the file cannot be read. The last file's are kept
/// while it is unchanged (a PSD's layers come one after another).
fn psd_layers(path: &str) -> Option<PsdLayers> {
    type Seen = (String, u64, Option<std::time::SystemTime>, PsdLayers);
    thread_local! {
        static LAST: std::cell::RefCell<Option<Seen>> = const { std::cell::RefCell::new(None) };
    }
    let meta = std::fs::metadata(path).ok()?;
    let (len, modified) = (meta.len(), meta.modified().ok());
    LAST.with_borrow_mut(|last| {
        if last
            .as_ref()
            .is_none_or(|(p, l, m, _)| p != path || *l != len || *m != modified)
        {
            let bytes = std::fs::read(path).ok()?;
            let file = bae_interop_psd::format::PsdFile::from_bytes(&bytes).ok()?;
            let layers = file
                .layers()
                .iter()
                .map(|l| (l.layer_id(), l.name()))
                .collect();
            *last = Some((path.to_owned(), len, modified, std::rc::Rc::new(layers)));
        }
        last.as_ref().map(|(.., l)| l.clone())
    })
}

/// `ocio`: the project's configuration, where OCIO manages its colors.
fn asset(
    t: &PrimTree,
    id: u32,
    ocio: Option<&bae_color::ocio::Config>,
    out: &mut Chunks,
) -> Result<()> {
    // Sound and data files have none.
    let (w, h) = if !flag(t, "has_video", true) {
        (0, 0)
    } else {
        size(t)
    };
    let file = string(t, "file:original").filter(|f| !f.is_empty());
    let after = |out: &mut Chunks| {
        let mut ftgi = [0; 16];
        word(&mut ftgi, 4, 1);
        word(&mut ftgi, 8, u32::MAX);
        word(&mut ftgi, 12, 600);
        out.leaf(b"ftgi", &ftgi);
        out.text("");
    };
    if let Some(Value::Bytes(kept)) = value(t, super::KEPT_SOURCE)
        && let Some(source) = super::kept_source(kept, file)
    {
        out.list(b"Pin ", Chunks(source));
        after(out);
        return Ok(());
    }
    let mut pin = Chunks::default();
    let mut s = [0; 222];
    let mut opt;
    let mut alias = None;
    let mut psd = None;
    let mut art = None;
    if let Some(Value::Color(c)) = value(t, "solid_color") {
        put(&mut s, 22, *b"Soli");
        s[73] = 3;
        s[105] = 1;
        s[109] = 1;
        s[134] = 1;
        opt = vec![0; 282];
        put(&mut opt, 0, *b"Soli");
        opt[5] = 9;
        word(&mut opt, 6, 282);
        for (i, v) in [c[3], c[0], c[1], c[2]].into_iter().enumerate() {
            put(&mut opt, 10 + i * 4, (v as f32).to_be_bytes());
        }
        fixed(&mut opt[26..], name(t));
    } else if string(t, "kind") == Some("placeholder") || file.is_none() {
        // AE's placeholder: no file, its name in the options.
        s[105] = 1;
        s[109] = 1;
        s[115] = 1;
        s[134] = 1;
        opt = vec![0; 266];
        opt[5] = 2;
        word(&mut opt, 6, 266);
        fixed(&mut opt[10..], name(t));
        s[73] = 3;
        // Its length in seconds (as a fraction), its rate in 16.16.
        let (_, rate) = timing_of(t);
        let duration = length_of(t);
        let (length, base) = if duration.fract() == 0. {
            (duration as u32, 1)
        } else {
            ((duration * 600.).round() as u32, 600)
        };
        word(&mut s, 38, length);
        word(&mut s, 42, base);
        word(&mut s, 58, rate.2);
        word(&mut s, 152, rate.2);
    } else if let Some(path) = file {
        let (folder, file_name) = split_path(path);
        let importer = Importer::of_asset(t, file_name);
        // The frames' numbering (`super::footage_file`).
        let pattern = string(t, "sequence:pattern")
            .map(str::to_owned)
            .unwrap_or_else(|| numbered(file_name));
        let numbers = Some(pattern.as_str())
            .zip(folder)
            .filter(|_| string(t, "kind") == Some("sequence"))
            .and_then(|(p, folder)| Some((folder, p.split_once('#')?)));
        let sequence = numbers.is_some();
        let codec = importer.code;
        put(&mut s, 22, codec);
        s[63] = if w > 0 { importer.depth } else { 0 };
        s[64] = 1;
        s[65] = 1;
        s[69] = u8::from(matches!(&codec, b"oEXR" | b"LDOM"));
        s[73] = importer.alpha;
        // Interpret Footage, where the user can say so.
        let explicit = string(t, "alpha_mode").filter(|_| string(t, "kind") != Some("vector"));
        match explicit {
            Some("ignore") => (s[69], s[73]) = (0, 2),
            Some("premultiplied") => {
                (s[69], s[73]) = (1, 1);
                if let Some(Value::Color(c)) = value(t, "premultiply_color") {
                    for i in 0..3 {
                        s[70 + i] = (c[i] * 255.).round() as u8;
                    }
                }
            }
            // (BAE says so of every file that has alpha: with the 3 of a file without, AE
            // 26.2.1 shows it opaque.)
            Some("straight") => (s[69], s[73]) = (0, 0),
            _ => {}
        }
        if explicit.is_some() && s[63] == 24 {
            s[63] = 32;
        }
        if flag(t, "ae:invertAlpha", false) {
            s[69] |= 2;
            // AE looks at the file again for a mode of 3, and forgets this.
            s[73] %= 3;
        }
        s[79] = 1;
        word(&mut s, 208, number(t, "file:size", 0.) as u32);
        // When the file was modified: AE reads one of another time again.
        if let Some(Value::Int(ms)) = value(t, "file:mtime") {
            word(&mut s, 118, (ms.div_euclid(1000) + super::MAC_EPOCH) as u32);
        }
        // Whether the file (a sequence: its folder) is there as the project
        // is saved, as AE records it. AE looks every file up again when it
        // opens the project and does not go by this (AE 26.2.1).
        let present = if sequence {
            folder.is_some_and(|f| std::path::Path::new(f).exists())
        } else {
            std::path::Path::new(path).exists()
        };
        s[115] = u8::from(!present);
        opt = importer.options(w, h, file_name, name(t));
        // One layer of a PSD: its index in the importer's options (AE finds
        // the layer by it and fills in the rest: Photoshop's id, the bounds,
        // the name), and Photoshop's id when BAE has it.
        if let Some(layer) = psd_layer(t, path) {
            put(&mut opt, 14, (layer.index as i32).to_be_bytes());
            if let Some(id) = layer.id {
                put(&mut opt, 340, id.to_le_bytes());
            }
            fixed(&mut opt[344..600], &layer.name);
            psd = Some(layer);
        }
        // One of an Illustrator or PDF file, as `super::footage` reads it.
        let of_file = bae_model::art_layer::ArtLayer::read(|key| value(t, key));
        if let Some(layer) = of_file.filter(|_| &codec == b"TEXT") {
            word(&mut opt, 48, layer.of.unwrap_or(layer.index + 1));
            opt[61] = 1;
            fixed(&mut opt[68..582], &layer.name);
            for (i, side) in layer.area.iter().flatten().enumerate() {
                let side = (side * 65536.0).round() as i32;
                put(&mut opt, 16 + 4 * i, side.to_be_bytes());
            }
            art = Some(layer);
        }
        if importer.generic() {
            s[if sequence { 114 } else { 112 }] = 8;
            s[159] = 8;
        } else if sequence {
            s[114] = 8;
        }
        let audio = importer.audio && w == 0;
        if audio {
            // WAV needs its sample rate (and channels) from the file; one that
            // is offline or cannot be read, or another kind, is taken at
            // 48 kHz stereo.
            let (rate, channels) = (&codec == b"WAVE" && present)
                .then(|| wave_format(path).ok())
                .flatten()
                .unwrap_or((48000, 2));
            word(
                &mut s,
                38,
                (time(t, "duration", 0.) * f64::from(rate)).round() as u32,
            );
            word(&mut s, 42, rate);
            s[97] = 3;
            s[99] = 4;
            put(&mut s, 100, channels.to_be_bytes());
            double(&mut s, 160, f64::from(rate));
        } else if importer.movie || sequence {
            let (frames, rate) = timing_of(t);
            word(&mut s, 38, frames);
            word(&mut s, 42, rate.0);
            let still = sequence || &codec == b"LDOM";
            word(&mut s, 50, if still { 600 } else { rate.0 });
            word(&mut s, 58, rate.2);
            word(&mut s, 152, rate.2);
            // A movie's sound (AE reads its rate and channels from the file).
            if importer.movie && flag(t, "has_audio", false) {
                s[97] = 3;
                s[99] = 4;
                put(&mut s, 100, 2u16.to_be_bytes());
                double(&mut s, 160, 48000.);
            }
        } else {
            // A still: AE's rate of 600 (PNG and SVG 1, EXR 100).
            let rate = match &codec {
                b"\0SVG" => {
                    // 72 units to the inch.
                    (s[105], s[109]) = (72, 72);
                    1
                }
                b"png!" => 1,
                b"oEXR" => 100,
                _ => 600,
            };
            word(&mut s, 42, rate);
        }
        if !sequence {
            s[199] = 1;
            s[201] = 2;
        }
        if w > 0 {
            settings::interpret(t, importer.movie && !sequence, &mut s);
        }
        let windows = path.as_bytes().get(1) == Some(&b':') || path.starts_with("//");
        let mut names = Vec::new();
        let target = if let Some((folder, (prefix, rest))) = numbers {
            // The folder, and where the numbers are in the names.
            let suffix = rest.trim_start_matches('#');
            let first = number(t, "sequence:first_frame", 0.) as u32;
            let digits = pattern.matches('#').count() as u32;
            let more = (sequence_length(t) - 1).clamp(0, u32::MAX.into()) as u32;
            word(&mut s, 168, 2);
            word(&mut s, 172, first);
            word(&mut s, 176, first.saturating_add(more));
            word(&mut s, 180, digits);
            s[184] = 1;
            s[185] = u8::from(flag(t, "sequence:part", false));
            s[186] = u8::from(!prefix.is_empty());
            s[187] = u8::from(!suffix.is_empty());
            names.extend(
                [prefix, suffix]
                    .into_iter()
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned),
            );
            folder
        } else {
            path
        };
        // The ascend counts give a path relative to the project's folder,
        // unknown here. A folder's (a sequence's) is not looked up by its
        // full path when they are wrong; 0 means there is none (as AE writes
        // for a file it cannot find).
        let ascend = u32::from(!sequence);
        let mut file = Chunks::default();
        file.leaf(b"alas",serde_json::json!({"ascendcount_base":ascend,"ascendcount_target":ascend,"fullpath":if windows{target.replace('/',"\\")}else{target.to_owned()},"platform":if windows{1}else{0},"server_name":"","server_volume_name":"","target_is_folder":sequence}).to_string().as_bytes());
        let mut after = Chunks::default();
        for n in &names {
            after.text(n);
        }
        alias = Some((file, after));
    } else {
        unreachable!("a placeholder without a file");
    }
    word(&mut s, 30, w.into());
    word(&mut s, 34, h.into());
    if &s[22..26] == b"Soli" {
        word(&mut s, 42, 1);
    }
    // A still's (and a solid's) time base.
    if word_at(&s, 50) == 0 {
        word(&mut s, 50, 600);
    }
    let loops = match value(t, "loop") {
        Some(Value::Int(n)) => u32::try_from(*n).unwrap_or(1).clamp(1, 9999),
        _ => 1,
    };
    for (offset, n) in [(122, 12), (126, loops)] {
        word(&mut s, offset, n);
    }
    aspect(&mut s, 136, t);
    s[188..196].fill(255);
    // One layer of a PSD: Photoshop's id (when known) and the index, and
    // the canvas's size or the layer's own.
    if let Some(layer) = &psd {
        put(&mut s, 188, layer.id.unwrap_or(0).to_be_bytes());
        put(&mut s, 192, layer.index.to_be_bytes());
        s[199] = u8::from(layer.canvas);
    }
    if let Some(layer) = &art {
        word(&mut s, 192, layer.index);
        s[199] = u8::from(layer.area.is_none());
    }
    s[212] = 1;
    pin.leaf(b"sspc", &s);
    // One layer of a file: its name, which AE finds it by with the index.
    let of_psd = psd.as_ref().map(|l| l.name.as_str());
    pin.text((of_psd.or(art.as_ref().map(|l| l.name.as_str()))).unwrap_or(""));
    if let Some((a, names)) = alias {
        pin.list(b"Als2", a);
        pin.0.extend(names.0);
    }
    pin.leaf(b"opti", &opt);
    pin.leaf(b"pgui", &footage_colors::number(id));
    // Interpret As Linear Light: off, on, on for 32 bpc.
    let linear = match string(t, "linear_light") {
        Some("off") => 0,
        Some("on") => 1,
        _ => 2,
    };
    let code: [u8; 4] = s[22..26].try_into().expect("4 bytes");
    // (A sequence's file is its first frame.)
    let icc = file.and_then(|f| footage_colors::embedded(f, &code));
    let ocio = ocio.and_then(|config| {
        let chosen = string(t, "color_space").filter(|c| !c.is_empty());
        let chosen = chosen.and_then(|c| config.space_json(c));
        chosen.or_else(|| config.json_of_file(file?))
    });
    pin.list(
        b"CLRS",
        footage_colors::written(&code, linear, icc.as_deref(), ocio),
    );
    pin.text("");
    out.list(b"Pin ", pin);
    after(out);
    Ok(())
}

/// Encode an AE 26 project from the same comp-time interchange used by the JSX exporter.
/// `defs`: the app's effect definitions (AE takes each parameter's kind
/// from the plug-in, BAE its default and range from these).
///
/// What it cannot carry yet is found first, all of it, before anything is
/// encoded ([`unwritable`]): the error lists each with where it is.
pub fn encode(doc: &Interchange, defs: &dyn EffectDefs) -> Result<Vec<u8>> {
    let problems = unwritable(doc, defs);
    if !problems.is_empty() {
        return Err(Error::NotWritable(problems));
    }
    let doc = &*param_names::numbered(doc, defs);
    let defs = Definitions::new(doc, defs);
    let missing = missing_footage();
    let index = Index::new(doc, &defs, &missing, &HashMap::new(), 1);
    let effects = index.effect_definitions()?;
    super::verify::sound(essential::define_effects(
        encode_index(doc, index)?,
        effects,
    )?)
}

/// `original`, which was opened as `before`, with the changes since: `after`.
/// What the file has that BAE cannot write (an effect's own data) stays where
/// it is not changed ([`MARK`]). The result is a file of AE 26, also of one an
/// older AE saved ([`versions::current`]).
pub fn encode_edits(
    original: &[u8],
    before: &Interchange,
    after: &Interchange,
    defs: &dyn EffectDefs,
) -> Result<Vec<u8>> {
    let current = versions::current(original);
    if let Some(version) = versions::older(original).filter(|_| current.is_none()) {
        return Err(format_error(format!("a file of AE {version}, too old")));
    }
    let original = current.as_deref().unwrap_or(original);
    // Both, so that an expression nobody changed stays as the file has it.
    let (before, after) = (
        &*param_names::numbered(before, defs),
        &*param_names::numbered(after, defs),
    );
    let (was, is) = (
        Definitions::new(before, defs),
        Definitions::new(after, defs),
    );
    let missing = missing_footage();
    // Past all the file has: BAE does not know of all of it.
    let free = super::update::last_id(original).saturating_add(1);
    let mut old = Index::new(before, &was, &missing, &HashMap::new(), 1);
    let mut new = Index::new(after, &is, &missing, &old.ids, free);
    (old.marks, new.marks) = (true, true);
    (old.defaults, new.defaults) = (true, true);
    // Ids of published properties the file does not have yet. Those it has are
    // put back after (`update::patch_filled`), one for one: were they made as
    // these are, from the entries' names at an earlier save, one could stand
    // for two.
    let salt = super::update::controllers_hash(original);
    (old.salt, new.salt) = (salt, salt);
    let effects = new.effect_definitions()?;
    // What is in other surroundings than it was: what AE left out of it is
    // something else now.
    let were = old.surroundings();
    let fill = new
        .surroundings()
        .into_iter()
        .filter(|(id, now)| were.get(id).is_some_and(|was| was != now))
        .map(|(id, _)| id)
        .collect();
    let edited = super::update::patch_filled(
        original,
        &encode_index(before, old)?,
        &encode_index(after, new)?,
        &fill,
    )?;
    if edited.windows(MARK.len()).any(|w| w == MARK) {
        return Err(format_error("a changed part cannot be written"));
    }
    let edited = essential::define_effects(edited, effects)?;
    // Not one made worse. (A file of an old AE may be without the records.)
    if super::verify::unsound(original)?.is_some() {
        return Ok(edited);
    }
    super::verify::sound(edited)
}

fn encode_index(doc: &Interchange, mut index: Index<'_>) -> Result<Vec<u8>> {
    let mut fold = Chunks::default();
    fold.leaf(b"fdta", &[0; 14]);
    index.folder("", &mut fold, 0)?;
    if !index.folders.is_empty() {
        return Err(format_error("unreachable folder"));
    }
    let mut out = Chunks::default();
    out.0.extend(b"RIFX\0\0\0\0Egg!");
    out.number(b"svap", VERSION);
    let mut head = [0; 20];
    word(&mut head, 0, FORMAT);
    word(&mut head, 4, VERSION);
    head[8] = 128;
    word(&mut head, 12, index.next);
    word(&mut head, 16, index.next);
    out.leaf(b"head", &head);
    let depth = match doc
        .prims
        .iter()
        .find(|t| t.name == "project")
        .and_then(|p| string(p, "bit_depth"))
    {
        Some("32") => 2,
        Some("16") => 1,
        _ => 0,
    };
    let frames = doc
        .root("project")
        .is_some_and(|p| string(p, "time_display") == Some("frames"));
    let project = doc.root("project");
    let mut nh = [0; 32];
    nh[7] = 5;
    nh[8] = u8::from(frames);
    (nh[12], nh[15]) = (30, depth);
    let mut nnh = [0; 40];
    nnh[7] = 5;
    nnh[8] = u8::from(frames);
    (nnh[15], nnh[24]) = (30, depth);
    settings::headers(project, &mut nh, &mut nnh);
    out.leaf(b"nhed", &nh);
    out.leaf(b"nnhd", &nnh);
    out.leaf(b"adfr", &settings::sample_rate(project).to_be_bytes());
    out.leaf(b"qtlg", &[0]);
    let mut gpu = Chunks::default();
    gpu.text(settings::gpu(project));
    out.list(b"gpuG", gpu);
    out.number(b"mrid", 0);
    out.leaf(b"acer", &[u8::from(settings::scene_referred(project))]);
    out.list(b"CPPl", Chunks::default());
    let on = |a| project.is_some_and(|p| flag(p, a, false));
    let (profile, working_space) =
        super::color::written(project).ok_or_else(|| format_error("unsupported working space"))?;
    out.leaf(b"cpid", &profile);
    // One of the two: BAE does not blend with a gamma of 1 in a linear space.
    if on("linearize") {
        out.leaf(b"lnrp", &[1]);
    } else if on("blend_colors_using_gamma_1") {
        out.leaf(b"lnrb", &[1]);
    }
    // AE 26 defaults to gamma 2.4. Without dwga AE assumes 2.2.
    let gamma =
        settings::gamma_24(project).ok_or_else(|| format_error("unsupported working gamma"))?;
    out.number(b"dwga", u32::from(gamma) << 24);
    out.leaf(b"pcms", &[1]);
    out.text(settings::text(project, b"pcms"));
    out.leaf(b"PwCs", &[1]);
    out.leaf(b"Utf8", &working_space);
    out.leaf(b"pdvc", &[1]);
    out.text(settings::text(project, b"pdvc"));
    // AE's names for the project's expression engine.
    let mut engine = Chunks::default();
    engine.text(
        match doc
            .root("project")
            .and_then(|p| string(p, "expression_engine"))
        {
            Some("extendscript") => "extendscript",
            _ => "javascript-1.0",
        },
    );
    out.list(b"ExEn", engine);
    out.list(b"Fold", fold);
    // The workspace the project was saved in: its name's length, the name in
    // UTF-16LE, then in UTF-8. AE 26.2.1 says a project without it is
    // damaged (#1087).
    let workspace: Vec<u8> = "Default"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    out.leaf(b"wsns", &(workspace.len() as u16).to_be_bytes());
    out.leaf(b"wsnm", &workspace);
    out.text("Default");
    out.number(b"fcid", 0);
    out.leaf(b"oacc", &[0; 2]);
    let mut queue = Chunks::default();
    let mut rh = [0; 20];
    word(&mut rh, 0, 65538);
    word(&mut rh, 16, 1);
    queue.leaf(b"Rhed", &rh);
    queue.number(b"Rout", 0);
    queue.records(2246, 1, &[]);
    out.list(b"LRdr", queue);
    let len = u32::try_from(out.0.len() - 8).map_err(|_| format_error("RIFX exceeds 4 GiB"))?;
    word(&mut out.0, 4, len);
    Ok(out.0)
}

#[cfg(test)]
mod tests {
    /// After Effects 26.2.1 has the same record for an FBX as for a GLB.
    #[test]
    fn files_of_3d_models_are_models() {
        for file in ["a.glb", "a.gltf", "a.obj", "b/Walk.FBX"] {
            assert!(super::is_model(file), "{file}");
        }
        assert!(!super::is_model("a.png"));
    }

    #[test]
    fn pixel_aspect_is_a_fraction_as_in_ae() {
        for (x, f) in [
            (1., (1, 1)),
            (2., (2, 1)),
            (0.9, (9, 10)),
            (4. / 3., (4, 3)),
            (10. / 11., (10, 11)),
            (40. / 33., (40, 33)),
            // Kept as given.
            (1.3333, (13333, 10000)),
        ] {
            assert_eq!(super::fraction(x), f, "{x}");
        }
    }

    #[test]
    fn layer_times_are_exact_fractions_as_in_ae() {
        let pair = |seconds: f64| {
            let mut b = [0; 8];
            super::time_pair(&mut b, 0, seconds, 30720);
            (
                i32::from_be_bytes(b[..4].try_into().unwrap()),
                u32::from_be_bytes(b[4..].try_into().unwrap()),
            )
        };
        // On the comp's ticks.
        assert_eq!(pair(2.), (61440, 30720));
        assert_eq!(pair(-1.), (-30720, 30720));
        // A source's length: ten frames at 29.97 (as BAE's time unit gives
        // it), a sound's 50176 samples at 48 kHz.
        assert_eq!(pair(235_435_435. / 705_600_000.), (1000, 2997));
        assert_eq!(pair(50176. / 48000.), (392, 375));
    }

    #[test]
    fn file_paths_split_the_same_on_every_system() {
        use super::{extension, split_path};
        assert_eq!(split_path("/media/a.png"), (Some("/media"), "a.png"));
        assert_eq!(
            split_path(r"C:\media\seq\f_0001.exr"),
            (Some(r"C:\media\seq"), "f_0001.exr")
        );
        assert_eq!(
            split_path(r"\\server\share\a.mov"),
            (Some(r"\\server\share"), "a.mov")
        );
        assert_eq!(split_path("/a.png"), (Some("/"), "a.png"));
        assert_eq!(split_path(r"C:\a.png"), (Some(r"C:\"), "a.png"));
        assert_eq!(split_path("a.png"), (None, "a.png"));
        assert_eq!(extension("a.PNG"), Some("PNG"));
        assert_eq!(extension("f_0001.tar.exr"), Some("exr"));
        assert_eq!(extension(".hidden"), None);
        assert_eq!(extension("plain"), None);
    }

    #[test]
    fn sequence_patterns_number_the_last_digits() {
        use super::numbered;
        assert_eq!(numbered("frame_0010.png"), "frame_####.png");
        assert_eq!(numbered("镜头0010.png"), "镜头####.png");
        assert_eq!(numbered("0010.png"), "####.png");
        assert_eq!(numbered("a.b_007.exr"), "a.b_###.exr");
        assert_eq!(numbered("still.png"), "still.png");
        assert_eq!(numbered("镜头.png"), "镜头.png");
        assert_eq!(numbered("take12"), "take##");
    }
}

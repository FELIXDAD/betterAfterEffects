//! Layers that follow the .ai file they were copied from.
//!
//! Pasted artwork notes what it was made with ([`tag`]): each prim has a fingerprint of
//! every value it got, each layer which object it is. When the file is saved the same
//! objects are made from it again, in the same way, and laid beside the layers
//! ([`changes`]). A value that is as noted is nobody's in BAE: it follows. One that is not,
//! or that has keyframes or an expression, was changed in BAE and stays; when the file
//! changed the same one that is said, once. So is what BAE keeps although it is gone from
//! the file.
//!
//! Nothing here writes: [`Changes`] says what is to be done.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::sync::Arc;

use bae_model::{AttrSpec, BezierPath, PrimPath, PrimTree, PrimType, Stage, Value};
use kurbo::{Affine, Point, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::doc::AiImage;
use crate::paste::{Artwork, Copied, LAYERS_OF_ARTWORK, NestedComp, Placing};

pub use bae_model::artwork::{BEGUN, FROM, HOW, LINK, LINKS, OBJECT};

/// How artwork was put into its comp, to do the same again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub placing: Placing,
    /// The comp's size then.
    pub size: [f64; 2],
    /// Every object was a layer of its own.
    pub apart: bool,
    /// The document's name, and what its artboards are known by.
    pub title: String,
    pub boards: Vec<String>,
    /// From the first artboard's corner to the comp's, for what is on no artboard that
    /// was fitted to it.
    pub shift: [f64; 2],
    /// The artboard that is the comp, of a file that was opened ([`crate::comp_layers`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// All that was to see in the file is in the comp: so is what comes later.
    #[serde(default)]
    pub whole: bool,
    /// What there was in the file and not in the comp.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<u32>,
}

/// Which object a layer is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Object {
    /// Its layer in Illustrator.
    #[serde(rename = "in")]
    pub within: String,
    /// It has a name there. Else BAE may have numbered it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub named: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub numbered: bool,
    /// Its place among the others, the topmost first: two layers with the same one are
    /// copies of each other.
    #[serde(default)]
    pub n: usize,
    /// Position, rotation, scale, anchor point.
    #[serde(default)]
    pub at: [f64; 7],
    /// The size of the comp it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[u32; 2]>,
    /// The picture it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<u32>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // (serde calls it.)
fn is_false(v: &bool) -> bool {
    !v
}

const POSITION: &str = "transform:position";
const ANCHOR: &str = "transform:anchor_point";
const ROTATION: &str = "transform:rotation";
const SCALE: &str = "transform:scale";

/// What `BAE` has on layers for itself, whoever they are from.
const OURS: [&str; 6] = [FROM, OBJECT, LINK, "solo", "source", bae_model::AE_ID];

// ---------------------------------------------------------------- fingerprints

/// The same in every version: it is in the project.
fn hash(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut out = Hasher::new();
    bytes.into_iter().for_each(|b| out.add(b));
    out.end()
}

/// Of a value exactly, and about: read twice, the numbers of a file differ in what is
/// after the decimals it has.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Print {
    exact: u32,
    about: u32,
}

/// Where one value of a layer points is another path in every comp.
fn is_reference(value: &Value) -> bool {
    matches!(value, Value::PrimRef(_) | Value::AssetRef(_))
}

fn print(value: &Value) -> Print {
    Print {
        exact: exact(value),
        about: about(value),
    }
}

/// Of what is written to it. (FNV-1a.)
struct Hasher(u64);

impl Hasher {
    fn new() -> Self {
        Hasher(0xCBF2_9CE4_8422_2325)
    }

    fn add(&mut self, b: u8) {
        self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
    }

    fn end(&self) -> u32 {
        (self.0 ^ self.0 >> 32) as u32
    }
}

impl std::io::Write for Hasher {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        bytes.iter().for_each(|b| self.add(*b));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// [`exact`] of a name.
fn name_print(name: &str) -> u32 {
    exact(&Value::String(name.to_owned()))
}

fn exact(value: &Value) -> u32 {
    if is_reference(value) {
        return 0;
    }
    let mut out = Hasher::new();
    let _ = serde_json::to_writer(&mut out, value);
    out.end()
}

fn about(value: &Value) -> u32 {
    if is_reference(value) {
        return 0;
    }
    let steps = if matches!(value, Value::Bezier(_)) {
        20.0
    } else {
        500.0
    };
    let mut out = Hasher::new();
    let _ = write_about(value, steps, &mut out);
    out.end()
}

fn write_about(value: &Value, steps: f64, out: &mut Hasher) -> serde_json::Result<()> {
    /// JSON with its numbers in whole steps.
    struct Rounded(f64);

    impl serde_json::ser::Formatter for Rounded {
        fn write_f64<W: ?Sized + std::io::Write>(
            &mut self,
            out: &mut W,
            v: f64,
        ) -> std::io::Result<()> {
            // (No minus zero.)
            out.write_all(&(((v * self.0).round() + 0.0) as i64).to_le_bytes())
        }

        fn write_f32<W: ?Sized + std::io::Write>(
            &mut self,
            out: &mut W,
            v: f32,
        ) -> std::io::Result<()> {
            self.write_f64(out, f64::from(v))
        }
    }

    let mut to = serde_json::Serializer::with_formatter(out, Rounded(steps));
    serde::Serialize::serialize(value, &mut to)
}

/// Whether two values are the same but for how the numbers of a file are read.
fn near(a: &Value, b: &Value) -> bool {
    fn all(a: &Json, b: &Json, off: f64) -> bool {
        match (a, b) {
            (Json::Number(a), Json::Number(b)) => {
                let (a, b) = (a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0));
                (a - b).abs() <= off + 2e-6 * a.abs()
            }
            (Json::Array(a), Json::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| all(a, b, off))
            }
            (Json::Object(a), Json::Object(b)) => {
                let same = |(k, v): (&String, &Json)| b.get(k).is_some_and(|w| all(v, w, off));
                a.len() == b.len() && a.iter().all(same)
            }
            (a, b) => a == b,
        }
    }
    if a == b {
        return true;
    }
    if std::mem::discriminant(a) != std::mem::discriminant(b) {
        return false;
    }
    let off = if matches!(a, Value::Bezier(_)) {
        0.01
    } else {
        0.0015
    };
    match (serde_json::to_value(a), serde_json::to_value(b)) {
        (Ok(a), Ok(b)) => all(&a, &b, off),
        _ => false,
    }
}

// ---------------------------------------------------------------- noting

/// From one layer's number to the next one's: there is room for what comes between them.
const APART: usize = 1 << 12;

/// Notes in `artwork` what it is made with. `own`: attributes of the layers that are not from
/// the file.
pub fn tag(artwork: &mut Artwork, own: &[&str]) {
    let numbers = (1..=artwork.layers.len()).map(|n| n * APART);
    tag_as(artwork, own, numbers);
}

fn tag_as(artwork: &mut Artwork, own: &[&str], numbers: impl Iterator<Item = usize>) {
    let Artwork {
        layers,
        images,
        comps,
        ..
    } = artwork;
    for (layer, n) in layers.iter_mut().zip(numbers) {
        let mut object = object_of(&layer.spec.attrs).unwrap_or_default();
        object.n = n;
        object.at = place(|name| layer.spec.attrs.get(name)?.value.as_ref());
        let comp = comps.iter().find(|(l, _)| *l == layer.name);
        object.size = comp.map(|(_, c)| c.size);
        let image = images.iter().find(|(l, _)| *l == layer.name);
        object.picture = image.map(|(_, i)| picture(i));
        note(layer, own);
        if let Ok(object) = serde_json::to_string(&object) {
            let object = AttrSpec::with_value(Value::String(object));
            layer.spec.attrs.insert(OBJECT.into(), object);
        }
    }
    comps.iter_mut().for_each(|(_, c)| tag(&mut c.artwork, own));
}

fn write_print(to: &mut String, mark: &str, name: &str, print: Print) {
    let Print { exact, about } = print;
    let _ = write!(to, "{mark}{name}:{exact:x}.{about:x} ");
}

/// Fingerprints on `tree` and all in it.
fn note(tree: &mut PrimTree, own: &[&str]) {
    let mut from = String::new();
    for (name, spec) in &tree.spec.attrs {
        let Some(value) = spec
            .value
            .as_ref()
            .filter(|_| !OURS.contains(&name.as_ref()))
        else {
            continue;
        };
        let mark = if own.contains(&name.as_ref()) {
            "="
        } else {
            ""
        };
        write_print(&mut from, mark, name, print(value));
    }
    let from = Value::String(from.trim_end().to_owned());
    (tree.spec.attrs).insert(FROM.into(), AttrSpec::with_value(from));
    tree.children.iter_mut().for_each(|c| note(c, own));
}

fn object_of(attrs: &bae_model::AttrMap) -> Option<Object> {
    match attrs.get(OBJECT)?.value.as_ref()? {
        Value::String(s) => serde_json::from_str(s).ok(),
        _ => None,
    }
}

/// [`Object::at`].
fn place<'v>(value: impl Fn(&str) -> Option<&'v Value>) -> [f64; 7] {
    let two = |name, or: f64| match value(name) {
        Some(Value::Vec3([x, y, _]) | Value::Vec2([x, y])) => [*x, *y],
        _ => [or; 2],
    };
    let turned = match value(ROTATION) {
        Some(Value::Float(v)) => *v,
        _ => 0.0,
    };
    let ([x, y], [w, h], [a, b]) = (two(POSITION, 0.0), two(SCALE, 100.0), two(ANCHOR, 0.0));
    [x, y, turned, w, h, a, b]
}

/// What an image is.
fn picture(image: &AiImage) -> u32 {
    match (&image.pixels, &image.file) {
        (Some(pixels), _) => {
            let size = image.size.iter().flat_map(|v| v.to_le_bytes());
            hash(size.chain(pixels.iter().copied()))
        }
        (None, Some(file)) => hash(file.to_string_lossy().bytes()),
        _ => 0,
    }
}

// ---------------------------------------------------------------- what there is

struct Was {
    print: Print,
    /// BAE had it from the start.
    own: bool,
    /// [`Old::touched`], once it was asked.
    touched: Cell<Option<bool>>,
}

/// A prim made of artwork, as it is now.
struct Old<'s> {
    path: PrimPath,
    kind: Option<&'s PrimType>,
    attrs: BTreeMap<&'s str, &'s AttrSpec>,
    was: BTreeMap<String, Was>,
    object: Option<Object>,
    children: Vec<Old<'s>>,
    /// There is something in it that is not from the file.
    more: bool,
    /// The comp it shows, and its layers.
    comp: Option<(PrimPath, Vec<Old<'s>>)>,
}

impl<'s> Old<'s> {
    /// `None`: it was not made of artwork.
    fn read(stage: &'s Stage, path: &PrimPath, depth: usize) -> Option<Self> {
        let view = stage.prim(path)?;
        let Value::String(from) = view.value(FROM)? else {
            return None;
        };
        let one = |entry: &str| {
            let (name, print) = entry.rsplit_once(':')?;
            let (exact, about) = print.split_once('.')?;
            let hex = |s| u32::from_str_radix(s, 16).ok();
            let print = Print {
                exact: hex(exact)?,
                about: hex(about)?,
            };
            let own = name.starts_with('=');
            let name = name.trim_start_matches('=').to_owned();
            let touched = Cell::new(None);
            Some((
                name,
                Was {
                    print,
                    own,
                    touched,
                },
            ))
        };
        let was: BTreeMap<_, _> = from.split(' ').filter_map(one).collect();
        let names = view.attr_names();
        let attrs: BTreeMap<_, _> = names
            .into_iter()
            .filter_map(|n| Some((n, view.attr(n)?)))
            .filter(|(_, spec)| !spec.is_empty())
            .collect();
        let object = match view.value(OBJECT) {
            Some(Value::String(s)) => serde_json::from_str(s).ok(),
            _ => None,
        };
        let all = view.children();
        let children: Vec<_> = (all.iter())
            .filter_map(|c| Old::read(stage, c, depth))
            .collect();
        let mut old = Old {
            path: path.clone(),
            kind: view.prim_type(),
            attrs,
            was,
            object,
            more: children.len() < all.len(),
            children,
            comp: None,
        };
        let shows = old.object.as_ref().is_some_and(|o| o.size.is_some());
        if let (true, Some(Value::PrimRef(comp)), 0..16) = (shows, view.value("source"), depth) {
            let (inside, more) = layers_of(stage, comp, depth + 1);
            old.more |= more;
            old.comp = Some((comp.clone(), inside));
        }
        Some(old)
    }

    fn value(&self, name: &str) -> Option<&'s Value> {
        self.attrs.get(name)?.value.as_ref()
    }

    /// Whether somebody changed `name` in BAE: its value, or gave it keyframes, or an
    /// expression, or took it away.
    fn touched(&self, name: &str) -> bool {
        let spec = self.attrs.get(name);
        if spec.is_some_and(|s| s.is_animated() || s.expression.is_some()) {
            return true;
        }
        let now = spec.and_then(|s| s.value.as_ref());
        let Some(was) = self.was.get(name) else {
            return now.is_some();
        };
        let ask = || match now {
            Some(now) if is_reference(now) => was.print.exact != 0,
            // (Pasted beside one of its name it has a number after that.)
            Some(Value::String(now)) if name == "name" => {
                let (plain, number) = now.rsplit_once(' ').unwrap_or((now, ""));
                let is = |s: &str| name_print(s) == was.print.exact;
                let counted = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
                !is(now) && !(counted && is(plain))
            }
            Some(now) => exact(now) != was.print.exact,
            None => true,
        };
        let touched = was.touched.get().unwrap_or_else(ask);
        was.touched.set(Some(touched));
        touched
    }

    /// Nobody changed or added anything in it.
    fn pristine(&self) -> bool {
        let known = |name: &&str| OURS.contains(name) || !self.touched(name);
        let gone = |name: &String| !self.attrs.contains_key(name.as_str());
        !self.more
            && self.attrs.keys().all(known)
            && !self.was.keys().any(gone)
            && self.children.iter().all(Old::pristine)
            && self.comp.iter().flat_map(|(_, l)| l).all(Old::pristine)
    }

    fn kind_token(&self) -> Option<&str> {
        self.value("kind").and_then(Value::as_str)
    }

    fn shown_name(&self) -> String {
        match self.value("name") {
            Some(Value::String(name)) => name.clone(),
            _ => self.path.name().to_owned(),
        }
    }
}

/// The layers of `comp` made of artwork, and whether it has others.
fn layers_of<'s>(stage: &'s Stage, comp: &PrimPath, depth: usize) -> (Vec<Old<'s>>, bool) {
    let folder = comp.child("layers");
    let all = folder.map(|f| stage.children(&f)).unwrap_or_default();
    let layers: Vec<_> = all
        .iter()
        .filter_map(|l| Old::read(stage, l, depth))
        .collect();
    let more = layers.len() < all.len();
    (layers, more)
}

// ---------------------------------------------------------------- which is which

fn is_kind(new: &PrimTree, old: &Old<'_>) -> bool {
    let token = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_owned);
    let kind = token(new.spec.attrs.get("kind").and_then(|a| a.value.as_ref()));
    new.spec.prim_type.as_ref() == old.kind && kind.as_deref() == old.kind_token()
}

fn name_of(new: &PrimTree) -> Option<&str> {
    new.spec.attrs.get("name")?.value.as_ref()?.as_str()
}

/// Whether BAE made up this name of something in a shape layer.
fn is_made_up(name: &str) -> bool {
    let (word, number) = name.rsplit_once(' ').unwrap_or((name, ""));
    let words = [
        "Group",
        "Path",
        "Fill",
        "Stroke",
        "Gradient Fill",
        "Gradient Stroke",
        "Mask",
    ];
    words.contains(&word) && number.bytes().all(|b| b.is_ascii_digit())
}

/// Attributes that say where a layer is, not what it is.
fn is_place(name: &str) -> bool {
    matches!(name, POSITION | ANCHOR | ROTATION | SCALE)
}

/// Whether `new` is what `old` was made of; `place`: and where it was. `by`: its outlines moved
/// by so much.
fn same(old: &Old<'_>, new: &PrimTree, place: bool, by: [f64; 2]) -> bool {
    let counts = |name: &str| name != "name" && !OURS.contains(&name) && (place || !is_place(name));
    let mut count = 0;
    for (name, spec) in new.spec.attrs.iter().filter(|(n, _)| counts(n)) {
        let (Some(value), Some(was)) = (&spec.value, old.was.get(name.as_ref())) else {
            return false;
        };
        count += 1;
        let back;
        let value = match value {
            Value::Bezier(path) if by != [0.0; 2] => {
                back = Value::Bezier(from(path, by));
                &back
            }
            value => value,
        };
        let is = match old.value(name) {
            Some(_) if is_reference(value) => true,
            Some(now) if near(value, now) => true,
            Some(_) if !old.touched(name) => false,
            _ => about(value) == was.print.about,
        };
        if !is {
            return false;
        }
    }
    let had = old.was.iter().filter(|(n, w)| counts(n) && !w.own).count();
    count == had
        && old.kind == new.spec.prim_type.as_ref()
        && old.children.len() == new.children.len()
        && (old.children.iter().zip(&new.children)).all(|(o, n)| same(o, n, true, by))
}

/// `path`, measured from another point.
fn from(path: &BezierPath, [x, y]: [f64; 2]) -> Arc<BezierPath> {
    let mut path = path.clone();
    for v in &mut path.vertices {
        *v = [v[0] - x, v[1] - y];
    }
    Arc::new(path)
}

/// The outlines and the letters of what a prim was made of, about.
fn shape_of_old(old: &Old<'_>, out: &mut Vec<u32>) {
    if let Some(was) = old.was.get("path") {
        out.push(was.print.about);
    }
    if let Some(was) = old.was.get("text:source") {
        out.push(match old.value("text:source") {
            Some(Value::TextDocument(d)) if !old.touched("text:source") => hash(d.text.bytes()),
            _ => was.print.about,
        });
    }
    old.children.iter().for_each(|c| shape_of_old(c, out));
}

fn shape_of_new(new: &PrimTree, out: &mut Vec<u32>) {
    for name in ["path", "text:source"] {
        match new.spec.attrs.get(name).and_then(|s| s.value.as_ref()) {
            Some(Value::TextDocument(d)) => out.push(hash(d.text.bytes())),
            Some(value) => out.push(about(value)),
            None => {}
        }
    }
    new.children.iter().for_each(|c| shape_of_new(c, out));
}

/// All of a prim but where it is and what it is called, about: the paints, how many points.
fn look_of_old(old: &Old<'_>, out: &mut Vec<u32>) {
    let counts = |name: &str| !is_place(name) && !OURS.contains(&name) && name != "name";
    let was = old.was.iter().filter(|(n, w)| counts(n) && !w.own);
    for (name, was) in was {
        out.push(match old.value(name) {
            Some(Value::Bezier(path)) if name == "path" => path.vertices.len() as u32,
            _ => was.print.about,
        });
    }
    old.children.iter().for_each(|c| look_of_old(c, out));
}

fn look_of_new(new: &PrimTree, out: &mut Vec<u32>) {
    let counts = |name: &str| !is_place(name) && !OURS.contains(&name) && name != "name";
    let mut attrs: Vec<(&str, u32)> = (new.spec.attrs.iter())
        .filter(|(n, _)| counts(n))
        .filter_map(|(name, spec)| {
            let print = match spec.value.as_ref()? {
                Value::Bezier(path) if &**name == "path" => path.vertices.len() as u32,
                value => about(value),
            };
            Some((name.as_ref(), print))
        })
        .collect();
    attrs.sort_unstable();
    out.extend(attrs.into_iter().map(|(_, print)| print));
    new.children.iter().for_each(|c| look_of_new(c, out));
}

/// The first point of the first outline in it.
fn point_of_new(new: &PrimTree) -> Option<[f64; 2]> {
    let path = new.spec.attrs.get("path").and_then(|s| s.value.as_ref());
    if let Some(Value::Bezier(path)) = path {
        return path.vertices.first().copied();
    }
    new.children.iter().find_map(point_of_new)
}

/// `None` also where it was changed in BAE.
fn point_of_old(old: &Old<'_>) -> Option<[f64; 2]> {
    if let Some(Value::Bezier(path)) = old.value("path") {
        let first = path.vertices.first();
        return first.filter(|_| !old.touched("path")).copied();
    }
    old.children.iter().find_map(point_of_old)
}

/// What is where, for those near a point.
#[derive(Default)]
struct Grid {
    cells: HashMap<[i64; 2], Vec<usize>>,
    /// Of these it is not known.
    anywhere: Vec<usize>,
}

impl Grid {
    fn new(points: impl Iterator<Item = (usize, Option<[f64; 2]>)>) -> Self {
        let mut out = Grid::default();
        for (i, point) in points {
            match point {
                Some(p) => out.cells.entry(Self::cell(p)).or_default().push(i),
                None => out.anywhere.push(i),
            }
        }
        out
    }

    fn cell(p: [f64; 2]) -> [i64; 2] {
        p.map(|v| v.floor() as i64)
    }

    /// The first that `is` of those that may be less than one from `p`.
    fn find(&self, p: Option<[f64; 2]>, is: impl Fn(usize) -> bool) -> Option<usize> {
        let cells = p.map(Self::cell).into_iter().flat_map(|[x, y]| {
            let around = |v: i64| [v, v.saturating_sub(1), v.saturating_add(1)];
            around(x)
                .into_iter()
                .flat_map(move |x| around(y).map(|y| [x, y]))
        });
        let near = cells.filter_map(|c| self.cells.get(&c));
        let first = |all: &Vec<usize>| all.iter().copied().find(|i| is(*i));
        near.chain([&self.anywhere]).filter_map(first).min()
    }
}

/// What tells an object of the file from others, about.
fn sign(new: &PrimTree) -> u32 {
    let mut out = Vec::new();
    shape_of_new(new, &mut out);
    let mut bytes: Vec<u8> = out.into_iter().flat_map(u32::to_le_bytes).collect();
    let [x, y, ..] = place(|name| new.spec.attrs.get(name)?.value.as_ref());
    bytes.extend([x, y].iter().flat_map(|v| (v.round() as i64).to_le_bytes()));
    bytes.extend(
        name_of(new)
            .filter(|n| !is_made_up(n))
            .unwrap_or("")
            .bytes(),
    );
    hash(bytes)
}

/// What is paired with what.
struct Pairs {
    /// For each new one.
    old: Vec<Option<usize>>,
    /// The old ones without one.
    free: Vec<bool>,
}

impl Pairs {
    fn set(&mut self, n: usize, o: Option<usize>) {
        if let Some(o) = o {
            (self.old[n], self.free[o]) = (Some(o), false);
        }
    }

    /// Those of `skip` stay alone.
    fn left(&self, skip: &[bool]) -> Vec<usize> {
        (0..self.old.len())
            .filter(|n| self.old[*n].is_none() && !skip[*n])
            .collect()
    }
}

/// Pairs what there is with what the file has: for each of `new` one of `old`, if it has
/// one. From what is certain to what is likely; `others`: known not to be any of them.
fn pair(old: &[&Old<'_>], new: &[&PrimTree], others: &HashSet<u32>) -> Vec<Option<usize>> {
    let mut pairs = Pairs {
        old: vec![None; new.len()],
        free: vec![true; old.len()],
    };
    let mut skip = vec![false; new.len()];
    let kind = |o: usize, n: usize| is_kind(new[n], old[o]);
    let at = |new: &PrimTree| place(|name| new.spec.attrs.get(name)?.value.as_ref());
    let sum = |[a, b]: [f64; 2], p: Option<[f64; 2]>| p.map(|[x, y]| [x + a, y + b]);
    // Nothing changed.
    let points: Vec<_> = old.iter().map(|o| point_of_old(o)).collect();
    let where_old = |o: usize| match &old[o].object {
        Some(object) => sum([object.at[0], object.at[1]], points[o]),
        None => points[o],
    };
    let grid = Grid::new((0..old.len()).map(|o| (o, where_old(o))));
    for (n, tree) in new.iter().enumerate() {
        let point = point_of_new(tree);
        let layer = object_of(&tree.spec.attrs).is_some();
        let [x, y, ..] = if layer { at(tree) } else { [0.0; 7] };
        let is = |o: usize| pairs.free[o] && kind(o, n) && same(old[o], tree, true, [0.0; 2]);
        let found = grid.find(sum([x, y], point), is);
        pairs.set(n, found);
    }
    if !others.is_empty() {
        for n in pairs.left(&skip) {
            skip[n] = others.contains(&sign(new[n]));
        }
    }
    // The same name in the same layer, on both sides only once.
    let named_new: Vec<Option<(u32, String)>> = new.iter().map(|n| key_of_new(n)).collect();
    let named_old: Vec<Option<(u32, String)>> = old.iter().map(|o| key_of_old(o)).collect();
    let once = |all: &[Option<(u32, String)>]| {
        let mut once = HashMap::<(u32, String), Option<usize>>::new();
        for (i, key) in all.iter().enumerate() {
            if let Some(key) = key {
                once.entry(key.clone())
                    .and_modify(|i| *i = None)
                    .or_insert(Some(i));
            }
        }
        once
    };
    let (once_old, once_new) = (once(&named_old), once(&named_new));
    for n in pairs.left(&skip) {
        let key = named_new[n].as_ref();
        let key = key.filter(|k| once_new.get(k).copied().flatten().is_some());
        let found = key.and_then(|k| once_old.get(k).copied().flatten());
        pairs.set(n, found.filter(|o| pairs.free[*o]));
    }
    // Only where it is changed, of a layer: what it shows is where it was in it.
    let grid = Grid::new((0..old.len()).map(|o| (o, points[o])));
    let mut words = HashMap::<Vec<u32>, Vec<usize>>::new();
    for o in (0..old.len()).filter(|o| pairs.free[*o] && points[*o].is_none()) {
        let shapes = gather(|v| shape_of_old(old[o], v));
        words.entry(shapes).or_default().push(o);
    }
    for n in pairs.left(&skip) {
        let is = |o: usize| pairs.free[o] && kind(o, n) && same(old[o], new[n], false, [0.0; 2]);
        let found = match point_of_new(new[n]) {
            Some(point) => grid.find(Some(point), is),
            None => {
                let shapes = gather(|v| shape_of_new(new[n], v));
                let all = words.get(&shapes).into_iter().flatten();
                all.copied().find(|o| is(*o))
            }
        };
        pairs.set(n, found);
    }
    // The same outlines in other paints.
    let is_there = |o: usize, n: usize| {
        let Some(object) = &old[o].object else {
            return false;
        };
        let (a, b) = (object.at, at(new[n]));
        (0..2).all(|k| (a[k] - b[k]).abs() < 0.5)
    };
    // Somebody gave them two names: two objects, unless little else is different.
    let differ = |o: usize, n: usize| {
        let names = named_old[o].as_ref().zip(named_new[n].as_ref());
        names.is_some_and(|(a, b)| a.0 != b.0)
    };
    let mut by_shape = Queues::new(&pairs, |o| gather(|v| shape_of_old(old[o], v)));
    for n in pairs.left(&skip) {
        let shapes = gather(|v| shape_of_new(new[n], v));
        let is = |o: usize| kind(o, n) && (!differ(o, n) || is_there(o, n));
        let found = by_shape.take(&shapes, &pairs.free, is);
        pairs.set(n, found);
    }
    // The outlines moved, in a layer that did not.
    let mut by_look = Queues::new(&pairs, |o| gather(|v| look_of_old(old[o], v)));
    for n in pairs.left(&skip) {
        let looks = gather(|v| look_of_new(new[n], v));
        let point = point_of_new(new[n]);
        let is = |o: usize| {
            let by = point.zip(points[o]);
            let by = by.map(|(a, b)| [a[0] - b[0], a[1] - b[1]]);
            kind(o, n) && by.is_some_and(|by| same(old[o], new[n], false, by))
        };
        let found = by_look.take(&looks, &pairs.free, is);
        pairs.set(n, found);
    }
    // The only one that is there, and was.
    let place_of = |v: [f64; 7]| Some([v[0], v[1]]);
    let left = pairs.left(&skip);
    let there = Grid::new(left.iter().map(|n| (*n, place_of(at(new[*n])))));
    let free = (0..old.len()).filter(|o| pairs.free[*o]);
    let was = Grid::new(free.filter_map(|o| Some((o, place_of(old[o].object.as_ref()?.at)))));
    for n in left {
        let here = place_of(at(new[n]));
        let Some(o) = was.find(here, |o| pairs.free[o] && is_there(o, n)) else {
            continue;
        };
        let another = was.find(here, |other| other != o && is_there(other, n));
        let more = there.find(here, |other| other != n && is_there(o, other));
        if another.is_none() && more.is_none() && !differ(o, n) {
            pairs.set(n, Some(o));
        }
    }
    // What is between the same two on both sides, where there is as much of a kind.
    let mut order: Vec<usize> = (0..old.len()).collect();
    order.sort_by_key(|o| old[*o].object.as_ref().map_or(*o, |object| object.n));
    let rank: HashMap<usize, usize> = order.iter().enumerate().map(|(i, o)| (*o, i)).collect();
    let mut start = 0;
    while start < new.len() {
        if pairs.old[start].is_some() {
            start += 1;
            continue;
        }
        let end = (start..new.len()).find(|n| pairs.old[*n].is_some());
        let end = end.unwrap_or(new.len());
        let low = start
            .checked_sub(1)
            .and_then(|n| pairs.old[n])
            .map(|o| rank[&o] + 1);
        let high = pairs.old.get(end).copied().flatten().map(|o| rank[&o]);
        let (low, high) = (low.unwrap_or(0), high.unwrap_or(order.len()));
        let between = order.get(low..high.max(low)).unwrap_or(&[]);
        let left = between.iter().copied().filter(|o| pairs.free[*o]);
        let left: Vec<usize> = left.collect();
        let come: Vec<usize> = (start..end).filter(|n| !skip[*n]).collect();
        let fit = |(o, n): (&usize, &usize)| kind(*o, *n) && !differ(*o, *n);
        if left.len() == come.len() && left.iter().zip(&come).all(fit) {
            for (o, n) in left.into_iter().zip(come) {
                pairs.set(n, Some(o));
            }
        }
        start = end;
    }
    pairs.old
}

/// The old ones that are alike in something, in their order.
struct Queues(HashMap<Vec<u32>, VecDeque<usize>>);

impl Queues {
    fn new(pairs: &Pairs, key: impl Fn(usize) -> Vec<u32>) -> Self {
        let mut out = HashMap::<Vec<u32>, VecDeque<usize>>::new();
        for o in (0..pairs.free.len()).filter(|o| pairs.free[*o]) {
            out.entry(key(o)).or_default().push_back(o);
        }
        Queues(out)
    }

    /// The first with this key that is `free` and `is` the one.
    fn take(&mut self, key: &[u32], free: &[bool], is: impl Fn(usize) -> bool) -> Option<usize> {
        /// Of many that are alike and still are not it, no more are looked at.
        const MOST: usize = 32;
        let all = self.0.get_mut(key).filter(|_| !key.is_empty())?;
        while all.front().is_some_and(|o| !free[*o]) {
            all.pop_front();
        }
        let mut free = all.iter().copied().filter(|o| free[*o]).take(MOST);
        free.find(|o| is(*o))
    }
}

fn gather(run: impl FnOnce(&mut Vec<u32>)) -> Vec<u32> {
    let mut out = Vec::new();
    run(&mut out);
    out
}

/// The name somebody gave it, and its layer.
fn key_of_new(new: &PrimTree) -> Option<(u32, String)> {
    let object = object_of(&new.spec.attrs);
    let name = name_of(new)?;
    match object {
        Some(o) => o.named.then(|| (name_print(name), o.within)),
        None => (!is_made_up(name)).then(|| (name_print(name), String::new())),
    }
}

fn key_of_old(old: &Old<'_>) -> Option<(u32, String)> {
    let name = old.was.get("name")?.print.exact;
    match &old.object {
        Some(o) => o.named.then_some((name, o.within.clone())),
        None => {
            let made_up = !old.touched("name") && is_made_up(&old.shown_name());
            (!made_up).then_some((name, String::new()))
        }
    }
}

// ---------------------------------------------------------------- what changed

/// What is to be done for the layers to be as the file is.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Values to set; `None` takes one away.
    pub set: Vec<(PrimPath, String, Option<Value>)>,
    /// Prims for a folder within a layer, each below the one of this name (`None`: first).
    pub insert: Vec<(PrimPath, PrimTree, Option<String>)>,
    /// Prims within layers.
    pub remove: Vec<PrimPath>,
    /// Children of a prim in the order they are to be in, wherever others are among them.
    pub order: Vec<(PrimPath, Vec<PrimPath>)>,
    /// Layers for a comp, each lot above one of its layers.
    pub layers: Vec<NewLayers>,
    /// Layers that go: nobody changed anything on them.
    pub gone: Vec<PrimPath>,
    /// The comps and pictures these showed: they go, too, when nothing shows them any more.
    pub items: Vec<PrimPath>,
    /// Another picture for a footage item that a layer shows.
    pub pictures: Vec<(PrimPath, AiImage)>,
    pub told: Told,
    /// How it is to be the next time.
    pub link: Option<Link>,
}

/// Layers the file has now and the comp not yet.
#[derive(Clone, Debug)]
pub struct NewLayers {
    pub comp: PrimPath,
    pub above: Option<PrimPath>,
    /// Without one that they are above: the one they are below.
    pub below: Option<PrimPath>,
    pub artwork: Artwork,
}

/// What the user is told, by the layers' names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub gone: Vec<String>,
    /// Changed in both: as in BAE.
    pub kept: Vec<String>,
    /// Gone from the file, and still here: something was changed on them in BAE.
    pub left: Vec<String>,
    /// So many of the file's objects were not found that none was deleted.
    pub lost: Vec<String>,
}

impl Changes {
    /// Whether anything in the comp is another.
    pub fn is_empty(&self) -> bool {
        let marks = |name: &str| OURS.contains(&name);
        self.set.iter().all(|(_, name, _)| marks(name))
            && self.insert.is_empty()
            && self.remove.is_empty()
            && self.order.is_empty()
            && self.layers.is_empty()
            && self.gone.is_empty()
            && self.pictures.is_empty()
    }
}

/// How `copied` is put into a comp of `size`, to be kept with its layers.
pub fn link(copied: &Copied, size: [f64; 2], placing: &Placing) -> Link {
    let page = copied.doc.artboards.first();
    let page_size = page.map_or(size, |p| p.size);
    let around = [0, 1].map(|i| ((size[i] - page_size[i]) / 2.0).round());
    let first = copied
        .boards
        .first()
        .map_or(Point::ZERO, |b| b.rect.origin());
    Link {
        placing: *placing,
        size,
        apart: copied.is_apart(placing),
        title: copied.title.clone(),
        boards: (copied.boards.iter().map(|b| b.id.clone()))
            .filter(|id| !id.is_empty())
            .collect(),
        shift: [around[0] + first.x, around[1] + first.y],
        board: copied.board.clone(),
        // (All of an artboard is there.)
        whole: placing.import,
        others: Vec::new(),
    }
}

/// The layers `copied`, all of a file, makes when it is put into a comp as `link` says.
fn again(link: &Link, copied: &Copied) -> Result<Artwork, String> {
    let placing = Placing {
        apart: Some(link.apart),
        ..link.placing
    };
    if placing.import {
        let made = crate::comp_layers(&on_board(link, copied)?, &placing);
        return made.map(|comp| comp.artwork).map_err(|e| e.to_string());
    }
    let first = copied
        .boards
        .first()
        .map_or(Point::ZERO, |b| b.rect.origin());
    let around = [link.shift[0] - first.x, link.shift[1] - first.y];
    let made = crate::paste::layers_again(copied, link.size, &link.placing, link.apart, around);
    let mut made = made.map_err(|e| e.to_string())?;
    if link.placing.outlines {
        drop_texts(&mut made);
    }
    Ok(made)
}

/// The texts became shapes, which know nothing of the file: they stay as they are.
fn drop_texts(artwork: &mut Artwork) {
    let is_text = |l: &PrimTree| l.spec.attrs.contains_key("text:source");
    artwork.layers.retain(|l| !is_text(l));
    let comps = artwork.comps.iter_mut();
    comps.for_each(|(_, comp)| drop_texts(&mut comp.artwork));
}

fn on_board(link: &Link, copied: &Copied) -> Result<Copied, String> {
    let is = |n: &usize| crate::paste::board_key(&copied.boards, *n) == link.board;
    let board = (0..copied.boards.len()).find(is);
    Ok(copied.on_board(board.ok_or("the artboard is not in it any more")?))
}

/// The layers that follow `link`, by the comp they are in.
fn followers<'s>(stage: &'s Stage, link: &PrimPath) -> Vec<(PrimPath, Vec<Old<'s>>)> {
    let mut out: Vec<(PrimPath, Vec<Old<'s>>)> = Vec::new();
    for layer in stage.prims_of(&PrimType::LAYER).iter() {
        let view = stage.prim(layer);
        let of = view.and_then(|v| v.value(LINK).and_then(|v| v.as_prim_ref()).cloned());
        let comp = layer.parent().and_then(|p| p.parent());
        let (Some(of), Some(comp)) = (of, comp) else {
            continue;
        };
        if of != *link {
            continue;
        }
        let Some(old) = Old::read(stage, layer, 0) else {
            continue;
        };
        match out.iter_mut().find(|(c, _)| *c == comp) {
            Some((_, layers)) => layers.push(old),
            None => out.push((comp, vec![old])),
        }
    }
    out
}

/// How a link prim says the artwork was put into the comp.
pub fn read_link(stage: &Stage, link: &PrimPath) -> Option<Link> {
    match stage.prim(link)?.value(HOW)? {
        Value::String(s) => serde_json::from_str(s).ok(),
        _ => None,
    }
}

/// What of the file `copied` is in the comp now that its layers begin to follow it: what
/// else there is does not come in later. The layers that were found, and those there are.
pub fn begin(
    stage: &Stage,
    link_path: &PrimPath,
    copied: &Copied,
) -> Result<(Link, usize, usize), String> {
    let mut link = read_link(stage, link_path).ok_or("no link")?;
    let artwork = again(&link, copied)?;
    let new: Vec<&PrimTree> = artwork.layers.iter().collect();
    // What is hidden is not copied, and nobody misses it.
    let missed = |tree: &PrimTree| link.placing.import || !is_off(tree);
    let layers: Vec<Old<'_>> = (followers(stage, link_path).into_iter())
        .flat_map(|(_, layers)| layers)
        .collect();
    let old: Vec<&Old<'_>> = one_of_each(&layers).iter().map(|o| o[0]).collect();
    let pairs = pair(&old, &new, &HashSet::new());
    let mut others = Vec::new();
    for (tree, old_at) in new.iter().zip(&pairs) {
        match old_at {
            None if missed(tree) => others.push(sign(tree)),
            None => {}
            // One layer for all of a layer of Illustrator's: some of it may not be there.
            Some(o) if !link.apart => {
                let (Some(was), Some(is)) = (contents_of(old[*o]), contents(tree)) else {
                    continue;
                };
                let inside: Vec<&PrimTree> = is.children.iter().collect();
                let was: Vec<&Old<'_>> = was.children.iter().collect();
                let pairs = pair(&was, &inside, &HashSet::new());
                let left = inside.iter().zip(pairs).filter(|(_, p)| p.is_none());
                others.extend(left.map(|(t, _)| sign(t)));
            }
            Some(_) => {}
        }
    }
    let found = pairs.iter().flatten().count();
    link.whole = others.is_empty() && found == old.len();
    link.others = others;
    Ok((link, found, old.len()))
}

fn contents(tree: &PrimTree) -> Option<&PrimTree> {
    tree.children.iter().find(|c| c.name == "contents")
}

fn contents_of<'o, 's>(old: &'o Old<'s>) -> Option<&'o Old<'s>> {
    old.children.iter().find(|c| c.path.name() == "contents")
}

/// The layers of each object: copies of one are together, the least changed first.
fn one_of_each<'o, 's>(layers: &'o [Old<'s>]) -> Vec<Vec<&'o Old<'s>>> {
    let mut out: Vec<Vec<&Old<'s>>> = Vec::new();
    let mut of: HashMap<usize, usize> = HashMap::new();
    for old in layers {
        let n = old.object.as_ref().map(|o| o.n);
        match n.and_then(|n| of.get(&n)) {
            Some(i) => out[*i].push(old),
            None => {
                of.extend(n.map(|n| (n, out.len())));
                out.push(vec![old]);
            }
        }
    }
    out.iter_mut()
        .for_each(|all| all.sort_by_key(|o| !o.pristine()));
    out
}

/// What changed in the file for the layers that follow `link`.
pub fn changes(stage: &Stage, link_path: &PrimPath, copied: &Copied) -> Result<Changes, String> {
    let link = read_link(stage, link_path).ok_or("no link")?;
    let artwork = again(&link, copied)?;
    let mut work = Work {
        stage,
        others: link.others.iter().copied().collect(),
        left_out: Vec::new(),
        whole: link.whole,
        import: link.placing.import,
        apart: link.apart,
        out: Changes::default(),
        done: HashSet::new(),
        used: HashMap::new(),
    };
    for (comp, layers) in followers(stage, link_path) {
        work.layers(&comp, &layers, &artwork, Some(link_path));
    }
    let mut others: Vec<u32> = std::mem::take(&mut work.left_out);
    others.sort_unstable();
    others.dedup();
    let mut out = work.out;
    let mut new = link.clone();
    new.others = others;
    if link.placing.import {
        // The comp is as large as the artboard, unless it was given another size.
        let board = on_board(&link, copied)?.board_size().unwrap_or(link.size);
        new.size = board.map(|v| v.ceil().clamp(1.0, 30_000.0));
        if new.size != link.size {
            for (comp, _) in followers(stage, link_path) {
                out.set.extend(resized(stage, &comp, link.size, new.size));
            }
        }
    }
    out.link = Some(new).filter(|new| *new != link);
    let names = [
        &mut out.told.changed,
        &mut out.told.kept,
        &mut out.told.left,
    ];
    for names in names {
        let mut seen = HashSet::new();
        names.retain(|n| seen.insert(n.clone()));
    }
    Ok(out)
}

struct Work<'s> {
    stage: &'s Stage,
    others: HashSet<u32>,
    /// What of the file is still not in the comp.
    left_out: Vec<u32>,
    whole: bool,
    /// The file was opened: what is hidden in it is a layer that is off.
    import: bool,
    apart: bool,
    out: Changes,
    /// The comps looked into: two layers can show one.
    done: HashSet<PrimPath>,
    /// [`pointed_to`] by comp.
    used: HashMap<PrimPath, HashSet<PrimPath>>,
}

/// The layers `trees` of `artwork`, and what they show.
fn some_of(artwork: &Artwork, trees: &[&PrimTree]) -> Artwork {
    let names: HashSet<&str> = trees.iter().map(|t| t.name.as_str()).collect();
    let (images, comps) = (artwork.images.iter(), artwork.comps.iter());
    Artwork {
        layers: trees.iter().map(|t| (*t).clone()).collect(),
        images: images
            .filter(|(l, _)| names.contains(l.as_str()))
            .cloned()
            .collect(),
        comps: comps
            .filter(|(l, _)| names.contains(l.as_str()))
            .cloned()
            .collect(),
        ..Artwork::default()
    }
}

fn linked(artwork: &mut Artwork, link: Option<&PrimPath>) {
    for layer in artwork.layers.iter_mut().filter(|_| link.is_some()) {
        let link = AttrSpec {
            value: link.cloned().map(Value::PrimRef),
            ..AttrSpec::default()
        };
        layer.spec.attrs.insert(LINK.into(), link);
    }
}

impl Work<'_> {
    /// `link`: of the layers that follow; `None` within a comp of theirs.
    fn layers(
        &mut self,
        comp: &PrimPath,
        layers: &[Old<'_>],
        artwork: &Artwork,
        link: Option<&PrimPath>,
    ) {
        let groups = one_of_each(layers);
        let old: Vec<&Old<'_>> = groups.iter().map(|g| g[0]).collect();
        let new: Vec<&PrimTree> = artwork.layers.iter().collect();
        let none = HashSet::new();
        let pairs = pair(
            &old,
            &new,
            if link.is_some() { &self.others } else { &none },
        );
        // Where the layers of the file are here, for what points to them.
        let folder = PrimPath::new(LAYERS_OF_ARTWORK).expect("valid path");
        let there = |tree: &PrimTree| folder.child(&tree.name).ok();
        let here: HashMap<PrimPath, PrimPath> = (new.iter().zip(&pairs))
            .filter_map(|(tree, o)| Some((there(tree)?, old[(*o)?].path.clone())))
            .collect();
        let mut order: Vec<PrimPath> = Vec::new();
        for (tree, at) in new.iter().zip(&pairs) {
            let Some(at) = at else {
                if link.is_some() && !self.whole && !is_off(tree) {
                    self.left_out.push(sign(tree));
                }
                continue;
            };
            let all = &groups[*at];
            if !is_kind(tree, all[0]) {
                self.replaced(comp, all, tree, artwork, link);
                continue;
            }
            for old in all {
                self.layer(old, tree, artwork, &here);
            }
            order.push(all[0].path.clone());
        }
        // New ones go between those they are between in the file.
        let all = layers.iter().filter_map(|l| l.object.as_ref());
        let mut taken: BTreeSet<usize> = all.map(|o| o.n).collect();
        let mut start = 0;
        while start < new.len() && (link.is_none() || self.whole) {
            let end = (start..new.len()).find(|n| pairs[*n].is_some());
            let end = end.unwrap_or(new.len());
            if end > start {
                let beside = |n: Option<usize>| Some(old[pairs.get(n?).copied().flatten()?]);
                let around = [beside(start.checked_sub(1)), beside(Some(end))];
                let mut come = new[start..end].to_vec();
                come.retain(|t| self.import || !is_off(t));
                if !come.is_empty() {
                    self.add(comp, around, &mut taken, &come, artwork, link);
                }
            }
            start = end + 1;
        }
        self.gone(comp, &groups, &pairs, link.is_some());
        self.sort(comp, layers, order);
    }

    /// The objects that are not in the file any more.
    fn gone(
        &mut self,
        comp: &PrimPath,
        groups: &[Vec<&Old<'_>>],
        pairs: &[Option<usize>],
        count: bool,
    ) {
        let found: HashSet<usize> = pairs.iter().flatten().copied().collect();
        let lost: Vec<&Vec<&Old<'_>>> = (groups.iter().enumerate())
            .filter(|(i, _)| !found.contains(i))
            .map(|(_, g)| g)
            .collect();
        // More than a third at once: more likely it is another file, or was not understood.
        if count && lost.len() * 3 > groups.len() {
            let names = lost.iter().map(|g| g[0].shown_name());
            self.out.told.lost.extend(names);
            return;
        }
        for old in lost.into_iter().flatten() {
            let name = old.shown_name();
            match old.pristine() && !self.is_used(comp, &old.path) && !is_locked(old) {
                true => {
                    self.goes(old);
                    self.out.told.gone.push(name);
                }
                false => self.out.told.left.push(name),
            }
        }
    }

    fn goes(&mut self, old: &Old<'_>) {
        self.out.gone.push(old.path.clone());
        let object = old.object.as_ref();
        let own = object.is_some_and(|o| o.size.is_some() || o.picture.is_some());
        if let (true, Some(Value::PrimRef(item) | Value::AssetRef(item))) =
            (own, old.value("source"))
        {
            self.out.items.push(item.clone());
        }
        let inside = old.comp.iter().flat_map(|(_, layers)| layers);
        for old in inside {
            if let Some(Value::PrimRef(item) | Value::AssetRef(item)) = old.value("source") {
                self.out.items.push(item.clone());
            }
        }
    }

    /// Lays the layers in the file's order, if they still are in the one they had from it.
    fn sort(&mut self, comp: &PrimPath, layers: &[Old<'_>], order: Vec<PrimPath>) {
        let n = |o: &Old<'_>| o.object.as_ref().map(|o| o.n);
        let of: HashMap<&PrimPath, &Old<'_>> = layers.iter().map(|l| (&l.path, l)).collect();
        let ordered: HashSet<&PrimPath> = order.iter().collect();
        let now: Vec<&PrimPath> = (layers.iter().map(|l| &l.path))
            .filter(|l| ordered.contains(l))
            .collect();
        let as_it_was = now.windows(2).all(|w| n(of[w[0]]) < n(of[w[1]]));
        if !as_it_was || now.iter().zip(&order).all(|(a, b)| *a == b) {
            return;
        }
        // They have the numbers of their new places.
        let mut numbers: Vec<_> = now.iter().filter_map(|l| n(of[*l])).collect();
        numbers.sort_unstable();
        // (Where they are may be noted anew already.)
        let mut noted: HashMap<PrimPath, Object> = HashMap::new();
        self.out.set.retain(|(path, name, value)| {
            let (OBJECT, Some(Value::String(s))) = (name.as_str(), value) else {
                return true;
            };
            let object = serde_json::from_str(s).ok();
            let object = object.filter(|_| ordered.contains(path));
            let ours = object.is_some();
            noted.extend(object.map(|o| (path.clone(), o)));
            !ours
        });
        for (path, n) in order.iter().zip(numbers) {
            let old = || of[path].object.clone().unwrap_or_default();
            let mut object = noted.remove(path).unwrap_or_else(old);
            object.n = n;
            self.write_object(path, &object);
        }
        if let Ok(folder) = comp.child("layers") {
            self.out.order.push((folder, order));
        }
    }

    fn write_object(&mut self, path: &PrimPath, object: &Object) {
        if let Ok(object) = serde_json::to_string(object) {
            let value = Some(Value::String(object));
            self.out.set.push((path.clone(), OBJECT.to_owned(), value));
        }
    }

    /// An object is a layer of another kind now: it is another layer.
    fn replaced(
        &mut self,
        comp: &PrimPath,
        all: &[&Old<'_>],
        tree: &PrimTree,
        artwork: &Artwork,
        link: Option<&PrimPath>,
    ) {
        for old in all {
            if old.pristine() && !self.is_used(comp, &old.path) && !is_locked(old) {
                let n = old.object.as_ref().map_or(0, |o| o.n);
                let mut new = NewLayers {
                    comp: comp.clone(),
                    above: Some(old.path.clone()),
                    below: None,
                    artwork: some_of(artwork, &[tree]),
                };
                tag_as(&mut new.artwork, &[], [n].into_iter());
                linked(&mut new.artwork, link);
                self.out.layers.push(new);
                self.goes(old);
                self.out.told.changed.push(old.shown_name());
            } else {
                self.out.told.kept.push(old.shown_name());
            }
        }
    }

    /// Whether something in `comp` points to its layer.
    fn is_used(&mut self, comp: &PrimPath, layer: &PrimPath) -> bool {
        let used = self.used.entry(comp.clone());
        let used = used.or_insert_with(|| pointed_to(self.stage, comp));
        used.contains(layer)
    }

    /// `around`: the layers above and below them. `taken`: the numbers the others have.
    fn add(
        &mut self,
        comp: &PrimPath,
        around: [Option<&Old<'_>>; 2],
        taken: &mut BTreeSet<usize>,
        trees: &[&PrimTree],
        artwork: &Artwork,
        link: Option<&PrimPath>,
    ) {
        let names = trees.iter().map(|t| name_of(t).unwrap_or("").to_owned());
        self.out.told.added.extend(names);
        let n = |o: Option<&Old<'_>>| Some(o?.object.as_ref()?.n);
        let [over, under] = around.map(n);
        let count = trees.len() + 1;
        let (from, step) = match (over, under) {
            (Some(over), Some(under)) => (over, under.saturating_sub(over) / count),
            (None, Some(under)) => (0, under / count),
            (_, None) => (taken.last().copied().unwrap_or(0), APART),
        };
        let mut new = NewLayers {
            comp: comp.clone(),
            above: around[1].map(|o| o.path.clone()),
            below: around[0].map(|o| o.path.clone()),
            artwork: some_of(artwork, trees),
        };
        // (Without room for all between the two their order is not followed any more.)
        let numbers = (1..).map(|i| from + i * step.max(1));
        let numbers: Vec<usize> = numbers
            .filter(|n| !taken.contains(n))
            .take(trees.len())
            .collect();
        taken.extend(&numbers);
        tag_as(&mut new.artwork, &[], numbers.into_iter());
        linked(&mut new.artwork, link);
        self.out.layers.push(new);
    }

    fn layer(
        &mut self,
        old: &Old<'_>,
        new: &PrimTree,
        artwork: &Artwork,
        here: &HashMap<PrimPath, PrimPath>,
    ) {
        let before = (
            self.out.set.len(),
            self.out.insert.len(),
            self.out.remove.len(),
        );
        let orders = self.out.order.len();
        let mut kept = self.place(old, new);
        kept |= self.prim(old, new, here, 0, before.0);
        let object = old.object.clone().unwrap_or_default();
        let mut now = object_of(&new.spec.attrs).unwrap_or_default();
        now.n = object.n;
        now.at = place(|name| new.spec.attrs.get(name)?.value.as_ref());
        let image = artwork.images.iter().find(|(l, _)| *l == new.name);
        now.picture = image.map(|(_, i)| picture(i));
        let comp = artwork.comps.iter().find(|(l, _)| *l == new.name);
        now.size = comp.map(|(_, c)| c.size);
        let mut more = false;
        if let Some((_, image)) = image
            && now.picture != object.picture
            && let Some(Value::PrimRef(item) | Value::AssetRef(item)) = old.value("source")
        {
            more = true;
            self.out.pictures.push((item.clone(), image.clone()));
        }
        if let (Some((_, new)), Some((path, inside))) = (comp, &old.comp)
            && self.done.insert(path.clone())
        {
            let (told, count) = (self.out.told.changed.len(), self.out.set.len());
            self.comp(path, inside, new, object.size);
            more |= self.out.told.changed.len() > told || self.out.set.len() > count;
        }
        // (The numbers of a file read twice are the same but for the last digits.)
        let moved = (0..7).any(|k| (now.at[k] - object.at[k]).abs() > 0.0015);
        if !moved {
            now.at = object.at;
        }
        if now != object {
            self.write_object(&old.path, &now);
        }
        let after = (
            self.out.set.len(),
            self.out.insert.len(),
            self.out.remove.len(),
        );
        let marks = |name: &str| name == OBJECT || name == FROM;
        let set = self.out.set[before.0.min(after.0)..].iter();
        let changed = set.clone().any(|(_, name, _)| !marks(name))
            || (after.1, after.2) != (before.1, before.2)
            || self.out.order.len() != orders
            || more;
        if changed {
            self.out.told.changed.push(old.shown_name());
        }
        if kept {
            self.out.told.kept.push(old.shown_name());
        }
    }

    /// The comp a layer shows. `size`: what it had from the file.
    fn comp(
        &mut self,
        path: &PrimPath,
        inside: &[Old<'_>],
        new: &NestedComp,
        size: Option<[u32; 2]>,
    ) {
        let view = self.stage.prim(path);
        let now = ["width", "height"].map(|name| match view.as_ref()?.value(name)? {
            Value::Int(v) => u32::try_from(*v).ok(),
            _ => None,
        });
        if size != Some(new.size) && now.map(Option::unwrap_or_default) == size.unwrap_or_default()
        {
            for (name, v) in ["width", "height"].into_iter().zip(new.size) {
                let value = Some(Value::Int(v.into()));
                self.out.set.push((path.clone(), name.to_owned(), value));
            }
        }
        self.layers(path, inside, &new.artwork, None);
    }

    /// Where a layer is. Moved in BAE it stays there, and what it shows moves on it as it
    /// did in the file. Whether something of both could not be had.
    fn place(&mut self, old: &Old<'_>, new: &PrimTree) -> bool {
        let Some(object) = &old.object else {
            return false;
        };
        let (was, is) = (
            object.at,
            place(|name| new.spec.attrs.get(name)?.value.as_ref()),
        );
        let own = old.touched(POSITION)
            || (old.touched(ANCHOR) && !old.was.contains_key(ANCHOR))
            || (old.was.contains_key(ANCHOR) && old.touched(ANCHOR));
        if !own {
            for name in [POSITION, ANCHOR] {
                self.attr(
                    old,
                    name,
                    new.spec.attrs.get(name).and_then(|s| s.value.as_ref()),
                );
            }
            return false;
        }
        let turn = |at: [f64; 7]| {
            Affine::rotate(at[2].to_radians())
                * Affine::scale_non_uniform(at[3] / 100.0, at[4] / 100.0)
        };
        let back = turn(was);
        if back.determinant().abs() < 1e-12 {
            return false;
        }
        // From where the layer had a point of the object to where it has it now.
        let moved = back.inverse() * Point::new(is[0] - was[0], is[1] - was[1]);
        let by = Vec2::new(was[5] - is[5], was[6] - is[6]) + moved.to_vec2();
        if by.hypot() < 0.0015 {
            return false;
        }
        let fixed = |name: &str| {
            let spec = old.attrs.get(name);
            spec.is_none_or(|s| !s.is_animated() && s.expression.is_none())
        };
        let three = |name: &str| match old.value(name) {
            Some(Value::Vec3(v)) => *v,
            Some(Value::Vec2([x, y])) => [*x, *y, 0.0],
            _ => [0.0; 3],
        };
        if fixed(ANCHOR) {
            let [x, y, z] = three(ANCHOR);
            let value = Some(Value::Vec3([x - by.x, y - by.y, z]));
            self.out
                .set
                .push((old.path.clone(), ANCHOR.to_owned(), value));
            return false;
        }
        if fixed(POSITION) {
            let number = |name: &str, or| match old.value(name) {
                Some(Value::Float(v)) => *v,
                _ => or,
            };
            let [w, h, _] = match old.value(SCALE) {
                Some(Value::Vec3(v)) => *v,
                _ => [100.0; 3],
            };
            let at = [0.0, 0.0, number(ROTATION, 0.0), w, h, 0.0, 0.0];
            let by = turn(at) * by.to_point();
            let [x, y, z] = three(POSITION);
            let value = Some(Value::Vec3([x + by.x, y + by.y, z]));
            self.out
                .set
                .push((old.path.clone(), POSITION.to_owned(), value));
            return false;
        }
        true
    }

    /// One value of a prim follows. Whether it was changed in both.
    fn attr(&mut self, old: &Old<'_>, name: &str, new: Option<&Value>) -> bool {
        let was = old.was.get(name).filter(|w| !w.own);
        let set = |out: &mut Changes, value: Option<Value>| {
            out.set.push((old.path.clone(), name.to_owned(), value));
        };
        match (new, was) {
            (Some(new), Some(was)) => match old.touched(name) {
                false => {
                    if !is_reference(new) && old.value(name).is_none_or(|now| !near(new, now)) {
                        set(&mut self.out, Some(new.clone()));
                    }
                    false
                }
                true => was.print.about != about(new),
            },
            // The file says more than it did.
            (Some(new), None) => match old.attrs.get(name) {
                None => {
                    set(&mut self.out, Some(new.clone()));
                    false
                }
                Some(spec) => spec.value.as_ref().is_none_or(|now| !near(new, now)),
            },
            (None, Some(_)) => match old.touched(name) {
                false => {
                    set(&mut self.out, None);
                    false
                }
                true => true,
            },
            (None, None) => false,
        }
    }

    /// All of a prim but where a layer is, and what is in it. What was set of it already is
    /// from `start` on.
    fn prim(
        &mut self,
        old: &Old<'_>,
        new: &PrimTree,
        here: &HashMap<PrimPath, PrimPath>,
        depth: usize,
        start: usize,
    ) -> bool {
        let layer = old.object.is_some();
        let numbered = |tree: &PrimTree| match object_of(&tree.spec.attrs) {
            Some(o) => o.numbered,
            None => name_of(tree).is_some_and(is_made_up),
        };
        let skip = |name: &str| {
            OURS.contains(&name)
                || layer && (name == POSITION || name == ANCHOR)
                || name == "name" && numbered(new)
        };
        let mut names: Vec<&str> = new.spec.attrs.keys().map(AsRef::as_ref).collect();
        let was = old
            .was
            .iter()
            .filter(|(_, w)| !w.own)
            .map(|(n, _)| n.as_str());
        names.extend(was.filter(|n| !new.spec.attrs.contains_key(n)));
        let mut kept = false;
        for name in names.into_iter().filter(|n| !skip(n)) {
            let value = new.spec.attrs.get(name).and_then(|s| s.value.as_ref());
            let value = value.map(|v| match v {
                Value::PrimRef(to) => Value::PrimRef(moved(to, here)),
                v => v.clone(),
            });
            kept |= self.attr(old, name, value.as_ref());
        }
        self.remember(old, new, start);
        kept | self.children(old, new, here, depth)
    }

    /// The fingerprints of what the file has now. A value that stays as it was keeps its own:
    /// it is of the one that is there.
    fn remember(&mut self, old: &Old<'_>, new: &PrimTree, start: usize) {
        let set: HashSet<&str> = (self.out.set[start..].iter())
            .filter(|(p, ..)| *p == old.path)
            .map(|(_, name, _)| name.as_str())
            .collect();
        let mut from = String::new();
        let mut same = true;
        for (name, spec) in &new.spec.attrs {
            let name = name.as_ref();
            let Some(value) = spec.value.as_ref().filter(|_| !OURS.contains(&name)) else {
                continue;
            };
            let was = old.was.get(name).filter(|w| !w.own);
            let stays = was.filter(|was| {
                !set.contains(name) && (!old.touched(name) || about(value) == was.print.about)
            });
            same &= stays.is_some();
            write_print(
                &mut from,
                "",
                name,
                stays.map_or_else(|| print(value), |w| w.print),
            );
        }
        let count = |of: &Old<'_>| of.was.values().filter(|w| !w.own).count();
        let now = from.matches(' ').count();
        if same && now == count(old) {
            return;
        }
        for (name, was) in old.was.iter().filter(|(_, w)| w.own) {
            write_print(&mut from, "=", name, was.print);
        }
        let from = Some(Value::String(from.trim_end().to_owned()));
        self.out.set.push((old.path.clone(), FROM.to_owned(), from));
    }

    fn children(
        &mut self,
        old: &Old<'_>,
        new: &PrimTree,
        here: &HashMap<PrimPath, PrimPath>,
        depth: usize,
    ) -> bool {
        let was: Vec<&Old<'_>> = old.children.iter().collect();
        let is: Vec<&PrimTree> = new.children.iter().collect();
        if was.is_empty() && is.is_empty() {
            return false;
        }
        // In one layer for all of an Illustrator layer the objects are here.
        let objects = !self.apart && depth == 1 && old.path.name() == "contents";
        let folders = old.object.is_some();
        let pairs = match folders {
            true => {
                let named = |t: &&PrimTree| was.iter().position(|o| o.path.name() == t.name);
                is.iter().map(named).collect()
            }
            false => {
                let none = HashSet::new();
                pair(&was, &is, if objects { &self.others } else { &none })
            }
        };
        let mut kept = false;
        let mut taken: HashSet<String> = self
            .stage
            .children(&old.path)
            .iter()
            .map(|c| c.name().to_owned())
            .collect();
        let mut above: Option<String> = None;
        let mut order = Vec::new();
        for (tree, at) in is.iter().zip(&pairs) {
            if let Some(at) = at {
                let start = self.out.set.len();
                kept |= self.prim(was[*at], tree, here, depth + 1, start);
                above = Some(was[*at].path.name().to_owned());
                order.push(was[*at].path.clone());
                continue;
            }
            if objects && !self.whole {
                self.left_out.push(sign(tree));
                continue;
            }
            let mut tree = (*tree).clone();
            note(&mut tree, &[]);
            let plain = tree.name.clone();
            let mut n = 2;
            while !taken.insert(tree.name.clone()) {
                tree.name = format!("{plain}_{n}");
                n += 1;
            }
            let name = tree.name.clone();
            point_here(&mut tree, here);
            (self.out.insert).push((old.path.clone(), tree, above.take()));
            above = Some(name);
        }
        let found: HashSet<usize> = pairs.iter().flatten().copied().collect();
        for (i, gone) in was.iter().enumerate() {
            if found.contains(&i) {
                continue;
            }
            match gone.pristine() {
                true => self.out.remove.push(gone.path.clone()),
                false => kept = true,
            }
        }
        let now: Vec<&PrimPath> = (was.iter().enumerate())
            .filter(|(i, _)| found.contains(i))
            .map(|(_, o)| &o.path)
            .collect();
        if !folders && now.iter().zip(&order).any(|(a, b)| *a != b) {
            self.out.order.push((old.path.clone(), order));
        }
        kept
    }
}

/// `to` within a layer of the artwork, where that layer is here.
fn moved(to: &PrimPath, here: &HashMap<PrimPath, PrimPath>) -> PrimPath {
    let of = here.iter().find(|(there, _)| there.is_prefix_of(to));
    let moved = of.and_then(|(there, here)| to.reparent(there, here));
    moved.unwrap_or_else(|| to.clone())
}

fn point_here(tree: &mut PrimTree, here: &HashMap<PrimPath, PrimPath>) {
    for spec in tree.spec.attrs.values_mut() {
        if let Some(Value::PrimRef(to)) = &mut spec.value {
            *to = moved(to, here);
        }
    }
    tree.children.iter_mut().for_each(|c| point_here(c, here));
}

/// Whether a layer made of the file is hidden there.
fn is_off(new: &PrimTree) -> bool {
    let enabled = new.spec.attrs.get("enabled").and_then(|a| a.value.as_ref());
    enabled == Some(&Value::Bool(false))
}

fn is_locked(old: &Old<'_>) -> bool {
    old.value("locked") == Some(&Value::Bool(true)) && old.touched("locked")
}

/// What has a comp that still has the size it `was` made with be as large as the artboard `is`.
fn resized(
    stage: &Stage,
    comp: &PrimPath,
    was: [f64; 2],
    is: [f64; 2],
) -> Vec<(PrimPath, String, Option<Value>)> {
    let view = stage.prim(comp);
    let names = ["width", "height"];
    let now = names.map(|name| match view.as_ref()?.value(name)? {
        Value::Int(v) => Some(*v as f64),
        _ => None,
    });
    if now != was.map(Some) {
        return Vec::new();
    }
    let one = |(name, v): (&str, f64)| {
        let value = Some(Value::Int(v as i64));
        (comp.clone(), name.to_owned(), value)
    };
    names.into_iter().zip(is).map(one).collect()
}

/// The layers of `comp` that others point to: their parent, their matte, whatever an effect
/// takes; and all of them where an expression may name one.
fn pointed_to(stage: &Stage, comp: &PrimPath) -> HashSet<PrimPath> {
    let mut out = HashSet::new();
    let folder = comp.child("layers");
    let layers = folder.map(|f| stage.children(&f)).unwrap_or_default();
    let mut names = false;
    let mut left: Vec<PrimPath> = layers.clone();
    while let Some(path) = left.pop() {
        let Some(view) = stage.prim(&path) else {
            continue;
        };
        for name in view.attr_names() {
            let Some(spec) = view.attr(name) else {
                continue;
            };
            let keys = spec.keyframes.values().map(|k| &k.value);
            for value in spec.value.iter().chain(keys) {
                if let Value::PrimRef(to) = value
                    && !path.self_and_ancestors().any(|p| p == to.as_str())
                {
                    out.insert(to.clone());
                }
            }
            let text = spec.expression.as_ref().map(|e| e.source.as_str());
            names |= text.is_some_and(|t| t.contains("layer("));
        }
        left.extend(stage.children(&path));
    }
    if names {
        out.extend(layers);
    }
    out
}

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

use std::collections::{BTreeMap, HashMap, HashSet};

use bae_model::{AttrSpec, PrimPath, PrimTree, PrimType, Stage, Value};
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

/// The same in every version: it is in the project. (FNV-1a.)
fn hash(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let one = |h: u64, b: u8| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
    let h = bytes.into_iter().fold(0xCBF2_9CE4_8422_2325, one);
    (h ^ h >> 32) as u32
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
    if is_reference(value) {
        return Print { exact: 0, about: 0 };
    }
    let json = serde_json::to_value(value).unwrap_or_default();
    let steps = if matches!(value, Value::Bezier(_)) {
        20.0
    } else {
        500.0
    };
    let mut about = Vec::new();
    rounded(&json, steps, &mut about);
    Print {
        exact: hash(json.to_string().into_bytes()),
        about: hash(about),
    }
}

fn rounded(json: &Json, steps: f64, out: &mut Vec<u8>) {
    match json {
        Json::Number(n) => {
            let v = (n.as_f64().unwrap_or(0.0) * steps).round();
            // (No minus zero.)
            out.extend(((v + 0.0) as i64).to_le_bytes());
        }
        Json::Array(all) => {
            out.push(b'[');
            all.iter().for_each(|v| rounded(v, steps, out));
        }
        Json::Object(all) => {
            for (key, v) in all {
                out.extend(key.bytes());
                rounded(v, steps, out);
            }
        }
        other => out.extend(other.to_string().bytes()),
    }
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

/// Notes in `artwork` what it is made with. `first`: the number of its first layer;
/// `own`: attributes of the layers that are not from the file.
pub fn tag(artwork: &mut Artwork, first: usize, own: &[&str]) {
    let Artwork {
        layers,
        images,
        comps,
        ..
    } = artwork;
    for (i, layer) in layers.iter_mut().enumerate() {
        let mut object = object_of(&layer.spec.attrs).unwrap_or_default();
        object.n = first + i;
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
    comps
        .iter_mut()
        .for_each(|(_, c)| tag(&mut c.artwork, 0, own));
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
        let Print { exact, about } = print(value);
        let mark = if own.contains(&name.as_ref()) {
            "="
        } else {
            ""
        };
        from += &format!("{mark}{name}:{exact:x}.{about:x} ");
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
            Some((name, Was { print, own }))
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
        let (now, was) = (spec.and_then(|s| s.value.as_ref()), self.was.get(name));
        match (now, was) {
            (None, None) => false,
            (Some(now), Some(was)) if is_reference(now) => was.print.exact != 0,
            // (Pasted beside one of its name it has a number after that.)
            (Some(Value::String(now)), Some(was)) if name == "name" => {
                let (plain, number) = now.rsplit_once(' ').unwrap_or((now, ""));
                let is = |s: &str| print(&Value::String(s.to_owned())).exact == was.print.exact;
                let counted = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
                !is(now) && !(counted && is(plain))
            }
            (Some(now), Some(was)) => print(now).exact != was.print.exact,
            _ => true,
        }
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

/// Whether `new` is what `old` was made of; `place`: and where it was.
fn same(old: &Old<'_>, new: &PrimTree, place: bool) -> bool {
    let counts = |name: &str| name != "name" && !OURS.contains(&name) && (place || !is_place(name));
    let mut count = 0;
    for (name, spec) in new.spec.attrs.iter().filter(|(n, _)| counts(n)) {
        let (Some(value), Some(was)) = (&spec.value, old.was.get(name.as_ref())) else {
            return false;
        };
        count += 1;
        let is = match old.value(name).filter(|_| !old.touched(name)) {
            Some(_) if is_reference(value) => true,
            Some(now) => near(value, now),
            None => print(value).about == was.print.about,
        };
        if !is {
            return false;
        }
    }
    let had = old.was.iter().filter(|(n, w)| counts(n) && !w.own).count();
    count == had
        && old.kind == new.spec.prim_type.as_ref()
        && old.children.len() == new.children.len()
        && (old.children.iter().zip(&new.children)).all(|(o, n)| same(o, n, true))
}

/// The outlines and the letters of what a prim was made of, about.
fn shape_of_old(old: &Old<'_>, out: &mut Vec<u32>) {
    for name in ["path", "text:source"] {
        if let Some(was) = old.was.get(name) {
            let now = old.value(name).filter(|_| !old.touched(name));
            out.push(now.map_or(was.print.about, |v| shape_of(name, v)));
        }
    }
    old.children.iter().for_each(|c| shape_of_old(c, out));
}

fn shape_of_new(new: &PrimTree, out: &mut Vec<u32>) {
    for name in ["path", "text:source"] {
        if let Some(value) = new.spec.attrs.get(name).and_then(|s| s.value.as_ref()) {
            out.push(shape_of(name, value));
        }
    }
    new.children.iter().for_each(|c| shape_of_new(c, out));
}

fn shape_of(_: &str, value: &Value) -> u32 {
    match value {
        Value::TextDocument(d) => hash(d.text.bytes()),
        value => print(value).about,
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

/// Pairs what there is with what the file has: for each of `new` one of `old`, if it has
/// one. From what is certain to what is likely; `others`: known not to be any of them.
fn pair(old: &[&Old<'_>], new: &[&PrimTree], others: &HashSet<u32>) -> Vec<Option<usize>> {
    let mut out = vec![None; new.len()];
    let mut free: Vec<bool> = vec![true; old.len()];
    let mut skip = vec![false; new.len()];
    let pass = |skip: &[bool],
                out: &mut Vec<Option<usize>>,
                free: &mut Vec<bool>,
                fits: &dyn Fn(usize, usize) -> bool| {
        for n in 0..new.len() {
            if out[n].is_some() || skip[n] {
                continue;
            }
            if let Some(o) = (0..old.len()).find(|o| free[*o] && fits(*o, n)) {
                (out[n], free[o]) = (Some(o), false);
            }
        }
    };
    pass(&skip, &mut out, &mut free, &|o, n| {
        is_kind(new[n], old[o]) && same(old[o], new[n], true)
    });
    for (n, new) in new.iter().enumerate() {
        skip[n] = out[n].is_none() && !others.is_empty() && others.contains(&sign(new));
    }
    // The same name in the same layer, on both sides only once.
    let named_new: Vec<Option<(String, String)>> = new.iter().map(|n| key_of_new(n)).collect();
    let named_old: Vec<Option<(u32, String)>> = old.iter().map(|o| key_of_old(o)).collect();
    let once_new = |k: &(String, String)| {
        let mut all = named_new.iter().flatten();
        all.by_ref().filter(|other| *other == k).count() == 1
    };
    let once_old = |k: &(u32, String)| {
        let all = named_old.iter().flatten();
        all.filter(|other| *other == k).count() == 1
    };
    pass(&skip, &mut out, &mut free, &|o, n| {
        let (Some(a), Some(b)) = (&named_old[o], &named_new[n]) else {
            return false;
        };
        let name = print(&Value::String(b.0.clone())).exact;
        *a == (name, b.1.clone()) && once_old(a) && once_new(b)
    });
    pass(&skip, &mut out, &mut free, &|o, n| {
        is_kind(new[n], old[o]) && same(old[o], new[n], false)
    });
    let shapes_old: Vec<Vec<u32>> = old.iter().map(|o| gather(|v| shape_of_old(o, v))).collect();
    let shapes_new: Vec<Vec<u32>> = new.iter().map(|n| gather(|v| shape_of_new(n, v))).collect();
    let at = |new: &PrimTree| place(|name| new.spec.attrs.get(name)?.value.as_ref());
    let is_there = |o: usize, n: usize| {
        let Some(object) = &old[o].object else {
            return false;
        };
        let (a, b) = (object.at, at(new[n]));
        (0..2).all(|k| (a[k] - b[k]).abs() < 0.5)
    };
    // Somebody gave them two names: two objects, unless little else is different.
    let differ = |o: usize, n: usize| {
        let (Some(a), Some(b)) = (&named_old[o], &named_new[n]) else {
            return false;
        };
        a.0 != print(&Value::String(b.0.clone())).exact
    };
    pass(&skip, &mut out, &mut free, &|o, n| {
        is_kind(new[n], old[o])
            && !shapes_new[n].is_empty()
            && shapes_old[o] == shapes_new[n]
            && (!differ(o, n) || is_there(o, n))
    });
    pass(&skip, &mut out, &mut free, &|o, n| {
        is_there(o, n) && !differ(o, n)
    });
    // What is between the same two on both sides, where there is as much of a kind.
    let mut order: Vec<usize> = (0..old.len()).collect();
    order.sort_by_key(|o| old[*o].object.as_ref().map_or(*o, |object| object.n));
    let rank: HashMap<usize, usize> = order.iter().enumerate().map(|(i, o)| (*o, i)).collect();
    let mut start = 0;
    while start < new.len() {
        if out[start].is_some() {
            start += 1;
            continue;
        }
        let end = (start..new.len()).find(|n| out[*n].is_some());
        let end = end.unwrap_or(new.len());
        let low = start
            .checked_sub(1)
            .and_then(|n| out[n])
            .map(|o| rank[&o] + 1);
        let high = out.get(end).copied().flatten().map(|o| rank[&o]);
        let (low, high) = (low.unwrap_or(0), high.unwrap_or(order.len()));
        let between = order.get(low..high.max(low)).unwrap_or(&[]);
        let left: Vec<usize> = between.iter().copied().filter(|o| free[*o]).collect();
        let come: Vec<usize> = (start..end).filter(|n| !skip[*n]).collect();
        if left.len() == come.len()
            && left
                .iter()
                .zip(&come)
                .all(|(o, n)| is_kind(new[*n], old[*o]) && !differ(*o, *n))
        {
            for (o, n) in left.into_iter().zip(come) {
                (out[n], free[o]) = (Some(o), false);
            }
        }
        start = end;
    }
    out
}

fn gather(run: impl FnOnce(&mut Vec<u32>)) -> Vec<u32> {
    let mut out = Vec::new();
    run(&mut out);
    out
}

/// The name somebody gave it, and its layer.
fn key_of_new(new: &PrimTree) -> Option<(String, String)> {
    let object = object_of(&new.spec.attrs);
    let name = name_of(new)?.to_owned();
    match object {
        Some(o) => o.named.then_some((name, o.within)),
        None => (!is_made_up(&name)).then_some((name, String::new())),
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
        whole: false,
        others: Vec::new(),
    }
}

/// The layers `copied`, all of a file, makes when it is put into a comp as `link` says.
fn again(link: &Link, copied: &Copied) -> Result<Artwork, String> {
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
    let layers: Vec<Old<'_>> = (followers(stage, link_path).into_iter())
        .flat_map(|(_, layers)| layers)
        .collect();
    let old: Vec<&Old<'_>> = one_of_each(&layers).iter().map(|o| o[0]).collect();
    let pairs = pair(&old, &new, &HashSet::new());
    let mut others = Vec::new();
    for (tree, old_at) in new.iter().zip(&pairs) {
        match old_at {
            None => others.push(sign(tree)),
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
    let mut out: Vec<(Option<usize>, Vec<&Old<'s>>)> = Vec::new();
    for old in layers {
        let n = old.object.as_ref().map(|o| o.n);
        match out.iter_mut().find(|(m, _)| n.is_some() && *m == n) {
            Some((_, all)) => all.push(old),
            None => out.push((n, vec![old])),
        }
    }
    let mut out: Vec<_> = out.into_iter().map(|(_, all)| all).collect();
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
        apart: link.apart,
        out: Changes::default(),
        done: HashSet::new(),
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
    apart: bool,
    out: Changes,
    /// The comps looked into: two layers can show one.
    done: HashSet<PrimPath>,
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
        let mut next = old
            .iter()
            .filter_map(|o| Some(o.object.as_ref()?.n + 1))
            .max();
        // From the bottom up: each new one goes above the one below it.
        let mut below: Option<PrimPath> = None;
        let mut order: Vec<PrimPath> = Vec::new();
        for (tree, at) in new.iter().zip(&pairs).rev() {
            let Some(at) = at else {
                if link.is_none() || self.whole {
                    let first = next.unwrap_or(0);
                    next = Some(first + 1);
                    self.add(comp, below.clone(), &[tree], artwork, first, link);
                    self.out
                        .told
                        .added
                        .push(name_of(tree).unwrap_or("").to_owned());
                } else {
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
            below = Some(all[0].path.clone());
            order.push(all[0].path.clone());
        }
        order.reverse();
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
        let used = pointed_to(self.stage, comp);
        for old in lost.into_iter().flatten() {
            let name = old.shown_name();
            match old.pristine() && !used.contains(&old.path) && !is_locked(old) {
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
        let now: Vec<&PrimPath> = (layers.iter().map(|l| &l.path))
            .filter(|l| order.contains(l))
            .collect();
        let as_it_was = now.windows(2).all(|w| n(of[w[0]]) < n(of[w[1]]));
        if as_it_was && now.iter().zip(&order).any(|(a, b)| *a != b) {
            if let Ok(folder) = comp.child("layers") {
                self.out.order.push((folder, order.clone()));
            }
            // They have the numbers of their new places.
            let mut numbers: Vec<_> = now.iter().filter_map(|l| n(of[*l])).collect();
            numbers.sort_unstable();
            for (path, n) in order.iter().zip(numbers) {
                let mut object = self.object_now(of[path]);
                object.n = n;
                self.write_object(path, &object);
            }
        }
    }

    /// A layer's [`Object`] with what was already decided about it.
    fn object_now(&self, old: &Old<'_>) -> Object {
        let mut set = self.out.set.iter().rev();
        let new = set.find(|(p, name, _)| *p == old.path && name == OBJECT);
        match new {
            Some((.., Some(Value::String(s)))) => serde_json::from_str(s).unwrap_or_default(),
            _ => old.object.clone().unwrap_or_default(),
        }
    }

    fn write_object(&mut self, path: &PrimPath, object: &Object) {
        let Ok(object) = serde_json::to_string(object) else {
            return;
        };
        self.out
            .set
            .retain(|(p, name, _)| p != path || name != OBJECT);
        let value = Some(Value::String(object));
        self.out.set.push((path.clone(), OBJECT.to_owned(), value));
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
        let used = pointed_to(self.stage, comp);
        for old in all {
            if old.pristine() && !used.contains(&old.path) && !is_locked(old) {
                let n = old.object.as_ref().map_or(0, |o| o.n);
                self.add(comp, Some(old.path.clone()), &[tree], artwork, n, link);
                self.goes(old);
                self.out.told.changed.push(old.shown_name());
            } else {
                self.out.told.kept.push(old.shown_name());
            }
        }
    }

    fn add(
        &mut self,
        comp: &PrimPath,
        above: Option<PrimPath>,
        trees: &[&PrimTree],
        artwork: &Artwork,
        first: usize,
        link: Option<&PrimPath>,
    ) {
        let has = |name: &String| trees.iter().any(|t| t.name == *name);
        let mut new = Artwork {
            layers: trees.iter().map(|t| (*t).clone()).collect(),
            images: (artwork.images.iter())
                .filter(|(l, _)| has(l))
                .cloned()
                .collect(),
            comps: (artwork.comps.iter())
                .filter(|(l, _)| has(l))
                .cloned()
                .collect(),
            ..Artwork::default()
        };
        tag(&mut new, first, &[]);
        if let Some(link) = link {
            for layer in &mut new.layers {
                let link = AttrSpec::with_value(Value::PrimRef(link.clone()));
                layer.spec.attrs.insert(LINK.into(), link);
            }
        }
        self.out.layers.push(NewLayers {
            comp: comp.clone(),
            above,
            artwork: new,
        });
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
        kept |= self.prim(old, new, here, 0);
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
                true => was.print.about != print(new).about,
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

    /// All of a prim but where a layer is, and what is in it.
    fn prim(
        &mut self,
        old: &Old<'_>,
        new: &PrimTree,
        here: &HashMap<PrimPath, PrimPath>,
        depth: usize,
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
        self.remember(old, new);
        kept | self.children(old, new, here, depth)
    }

    /// The fingerprints of what the file has now.
    fn remember(&mut self, old: &Old<'_>, new: &PrimTree) {
        let mut alone = PrimTree {
            children: Vec::new(),
            ..new.clone()
        };
        note(&mut alone, &[]);
        let Some(Value::String(mut from)) =
            alone.spec.attrs.get(FROM).and_then(|s| s.value.clone())
        else {
            return;
        };
        for (name, was) in old.was.iter().filter(|(_, w)| w.own) {
            let Print { exact, about } = was.print;
            from += &format!(" ={name}:{exact:x}.{about:x}");
        }
        // A value that stays as it was keeps its fingerprint: it is of the one that is there.
        let unchanged = |entry: &str| {
            let (name, _) = entry.rsplit_once(':')?;
            let was = old.was.get(name).filter(|w| !w.own)?;
            let mut set = self.out.set.iter().rev();
            let set = set.any(|(p, n, _)| *p == old.path && n == name);
            let value = new.spec.attrs.get(name)?.value.as_ref()?;
            let same = !set && (!old.touched(name) || print(value).about == was.print.about);
            let Print { exact, about } = was.print;
            same.then(|| format!("{name}:{exact:x}.{about:x}"))
        };
        let entries = from.split(' ').filter(|e| !e.is_empty());
        let entries = entries.map(|e| unchanged(e).unwrap_or_else(|| e.to_owned()));
        let from = Value::String(entries.collect::<Vec<_>>().join(" "));
        if old.value(FROM) != Some(&from) {
            self.out
                .set
                .push((old.path.clone(), FROM.to_owned(), Some(from)));
        }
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
                kept |= self.prim(was[*at], tree, here, depth + 1);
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

fn is_locked(old: &Old<'_>) -> bool {
    old.value("locked") == Some(&Value::Bool(true)) && old.touched("locked")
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

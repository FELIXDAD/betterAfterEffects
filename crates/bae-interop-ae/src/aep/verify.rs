//! Whether everything that was to be saved is in a file BAE wrote: read again
//! before it replaces anything.

use bae_model::ColdSort as _;
use std::collections::HashSet;

use bae_model::PrimTree;
use bae_model::effect::ae_name;

use super::{Chunk, Fields, format_error, parse_chunks, update};
use crate::{Error, Interchange};

/// `file` as it is, or an error when AE would not open it though BAE would:
/// two of its items, layers and comps' views have the same id (AE stops with
/// an internal error), one that is not a folder is without the records of its
/// views ("file data missing"), or a layer has to do with one that is not in
/// its comp ("cannot find layer ID"). No file of AE's own has any of these.
pub(super) fn sound(file: Vec<u8>) -> Result<Vec<u8>, Error> {
    match unsound(&file)? {
        Some(why) => Err(format_error(why)),
        None => Ok(file),
    }
}

/// What [`sound`] finds wrong with `file`.
pub(super) fn unsound(file: &[u8]) -> Result<Option<String>, Error> {
    /// The layers a layer has to do with: its parent, its matte, a light's
    /// picture (`ldta`) and
    /// those of its effects' parameters (`tdpi`).
    fn named(chunks: &[Chunk<'_>], out: &mut Vec<u32>) {
        for c in chunks {
            if c.is(b"ldta") {
                out.extend([132, 160].iter().filter_map(|at| Fields(c.data).u32(*at)));
                // An environment light's picture.
                let light = Fields(c.data).u8(131) == Some(1);
                out.extend(Fields(c.data).u32(40).filter(|_| light));
            } else if c.is(b"tdpi") {
                out.extend(Fields(c.data).u32(0));
            }
            named(&c.children, out);
        }
    }
    fn stranger(comp: &Chunk<'_>) -> Option<u32> {
        let layers = || comp.children.iter().filter(|c| c.is_list(b"Layr"));
        let id = |l: &Chunk<'_>| Fields(l.child(b"ldta")?.data).u32(0);
        let ids: HashSet<u32> = layers().filter_map(id).collect();
        let mut all = Vec::new();
        layers().for_each(|l| named(&l.children, &mut all));
        // 0 is none, as the numbers above all ids.
        let is_id = |n: &u32| (1..i32::MAX as u32).contains(n);
        all.into_iter()
            .filter(is_id)
            .find(|named| !ids.contains(named))
    }
    fn walk(chunks: &[Chunk<'_>], ids: &mut HashSet<u32>) -> Option<String> {
        // What the next view records are of.
        let mut without = None;
        for c in chunks {
            let id = match c.list.as_ref() {
                Some(b"Item") => c.child(b"idta").and_then(|d| Fields(d.data).u32(16)),
                Some(b"Layr" | b"DLay" | b"SLay" | b"CLay" | b"SecL") => {
                    c.child(b"ldta").and_then(|d| Fields(d.data).u32(0))
                }
                Some(b"Fold" | b"Sfdr") => {
                    if let Some(why) = walk(&c.children, ids) {
                        return Some(why);
                    }
                    continue;
                }
                _ => {
                    if c.is(b"fvdv") {
                        without = None;
                    }
                    continue;
                }
            };
            let id = id.unwrap_or(0);
            if !ids.insert(id) {
                return Some(format!("two things have the id {id}"));
            }
            // Folders have none.
            let viewed = c.list_child(b"Sfdr").is_none();
            if let Some(id) = std::mem::replace(&mut without, viewed.then_some(id)) {
                return Some(format!("{id} has no records of its views"));
            }
            if c.is_list(b"Item") {
                if let Some(layer) = stranger(c) {
                    return Some(format!("there is no layer {layer} in comp {id}"));
                }
                if let Some(why) = walk(&c.children, ids) {
                    return Some(why);
                }
            }
        }
        without.map(|id| format!("{id} has no records of its views"))
    }
    let chunks = parse_chunks(update::body(file)?, 0)?;
    Ok(walk(&chunks, &mut HashSet::new()))
}

/// How much there is of what a project is made of, comp by comp and layer by
/// layer.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Layer {
    effects: Vec<String>,
    masks: usize,
    shapes: usize,
    animators: usize,
    keyframes: usize,
}

struct Comp<'a> {
    name: &'a str,
    layers: Vec<(&'a str, Layer)>,
}

fn list<'a>(t: &'a PrimTree, name: &str) -> &'a [PrimTree] {
    let list = t.children.iter().find(|c| c.name == name);
    list.map_or(&[], |c| &c.children)
}

fn text<'a>(t: &'a PrimTree, attr: &str) -> Option<&'a str> {
    t.spec.attrs.get(attr)?.value.as_ref()?.as_str()
}

fn count(t: &PrimTree, ty: impl Fn(&PrimTree) -> usize + Copy) -> usize {
    ty(t) + t.children.iter().map(|c| count(c, ty)).sum::<usize>()
}

fn layer(t: &PrimTree) -> Layer {
    let effects = list(t, "effects");
    // Those a layer has in 2D and in 3D, its position together or not.
    let transform = |(name, _): &(&bae_model::AttrName, _)| {
        let name = name.strip_prefix("ae:ADBE_Transform_Group:ADBE_");
        name.is_some_and(|n| matches!(n, "Scale" | "Rotate_Z" | "Opacity"))
    };
    let attrs = t.spec.attrs.iter().filter(transform);
    // And of the effects' parameters, but the ones that show what is in the
    // effect's own data.
    let parameters = effects.iter().flat_map(|e| {
        let mn = text(e, "match_name").unwrap_or_default();
        // Paint and Puppet have theirs in strokes and pins.
        let own = mn != super::paint::EFFECT && mn != super::puppet::EFFECT;
        e.spec.attrs.iter().filter(move |(name, _)| {
            let id = bae_model::effect::param_id(name);
            own && id.is_some_and(|id| !super::shown::is_shown(mn, id))
        })
    });
    Layer {
        effects: effects
            .iter()
            .map(|e| ae_name(text(e, "match_name").unwrap_or_default()).to_owned())
            .collect(),
        masks: list(t, "masks").len(),
        shapes: list(t, "contents")
            .iter()
            .map(|c| count(c, |t| usize::from(t.spec.attrs.contains_key("match_name"))))
            .sum(),
        animators: list(t, "animators").len(),
        keyframes: attrs
            .chain(parameters)
            .map(|(_, a)| a.keyframes.len())
            .sum(),
    }
}

fn comps(doc: &Interchange) -> Vec<Comp<'_>> {
    let comps = doc.prims.iter().filter(|t| t.name == "comps");
    let mut comps: Vec<Comp<'_>> = comps
        .flat_map(|t| &t.children)
        .map(|t| Comp {
            name: text(t, "name").unwrap_or(&t.name),
            layers: list(t, "layers")
                .iter()
                .map(|l| (text(l, "name").unwrap_or(&l.name), layer(l)))
                .collect(),
        })
        .collect();
    // Those of one name in any order.
    let made_of = |c: &Comp<'_>| c.layers.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>();
    comps.cold_sort_by(|a, b| a.name.cmp(b.name).then_with(|| made_of(a).cmp(&made_of(b))));
    comps
}

/// What a file lacks, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// The comp, or the comp and the layer (`Comp › Layer`); empty for the
    /// whole project.
    pub place: String,
    /// `comps`, `layers`, `effects`, `masks`, `shapes`, `animators`,
    /// `keyframes`, or `file` when it cannot be read.
    pub what: &'static str,
    /// How many there are, and how many there should be.
    pub count: (usize, usize),
}

/// What of `doc` is not in `written`, an `.aep` of it ([`ReadBack::missing`]).
pub fn missing(doc: &Interchange, written: &[u8], keyframes: bool) -> Option<Missing> {
    match ReadBack::of(written) {
        Ok(back) => back.missing(doc, keyframes),
        Err(missing) => Some(missing),
    }
}

/// A file as it is when it is opened again.
pub struct ReadBack(Interchange);

impl ReadBack {
    pub fn of(written: &[u8]) -> Result<ReadBack, Missing> {
        super::read_as_named(written, "written.aep")
            .map(ReadBack)
            .map_err(|_| Missing {
                place: String::new(),
                what: "file",
                count: (0, 1),
            })
    }

    /// What of `doc` is not there: the first comp or layer that lacks something.
    /// `None`: all is. `keyframes`: count them too.
    pub fn missing(&self, doc: &Interchange, keyframes: bool) -> Option<Missing> {
        compared(doc, &self.0, keyframes)
    }

    /// `file`, which this was read from, so that `doc`, which it is of, has the
    /// same paths when it is opened again ([`super::path_names`]).
    pub fn with_path_names(&self, doc: &Interchange, file: Vec<u8>) -> Vec<u8> {
        super::path_names::keep(doc, &self.0, file)
    }
}

fn compared(doc: &Interchange, back: &Interchange, keyframes: bool) -> Option<Missing> {
    let lacks = |place: String, what, count| Some(Missing { place, what, count });
    let (ours, theirs) = (comps(doc), comps(back));
    if ours.len() != theirs.len() {
        return lacks(String::new(), "comps", (theirs.len(), ours.len()));
    }
    for (a, b) in ours.iter().zip(&theirs) {
        if a.layers.len() != b.layers.len() {
            return lacks(a.name.into(), "layers", (b.layers.len(), a.layers.len()));
        }
        for ((name, a_layer), (_, b_layer)) in a.layers.iter().zip(&b.layers) {
            let of = |l: &Layer| {
                [
                    ("effects", l.effects.len()),
                    ("masks", l.masks),
                    ("shapes", l.shapes),
                    ("animators", l.animators),
                    ("keyframes", if keyframes { l.keyframes } else { 0 }),
                ]
            };
            let place = || format!("{} › {name}", a.name);
            for ((what, is), (_, should)) in of(b_layer).into_iter().zip(of(a_layer)) {
                if is != should {
                    return lacks(place(), what, (is, should));
                }
            }
            // As many, but other ones.
            if a_layer.effects != b_layer.effects {
                return lacks(place(), "effects", (0, a_layer.effects.len()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every project AE made for the tests is sound: what is said of one that
    /// is not holds for BAE's.
    #[test]
    fn what_ae_writes_is_sound() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep");
        let mut count = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if !path.to_string_lossy().ends_with(".aep.gz") {
                continue;
            }
            let mut bytes = Vec::new();
            let file = std::fs::File::open(&path).unwrap();
            let mut gz = flate2::read::GzDecoder::new(file);
            std::io::Read::read_to_end(&mut gz, &mut bytes).unwrap();
            assert_eq!(unsound(&bytes).unwrap(), None, "{path:?}");
            count += 1;
        }
        assert!(count > 60);
    }
}

//! The names BAE's paths have, kept in an `.aep`.
//!
//! An `.aep` has the names the user sees; the reader makes the paths from them.
//! BAE's own may be others: a renamed layer keeps its path, and an item with one
//! of BAE's Chinese default names has the English one in it. What is random
//! starts from the path (`wiggle`, `random`, particles, grain, Dissolve), so it
//! would move otherwise once the project is opened again.
//!
//! Those that would be others are listed in the XMP metadata AE has after the
//! file's body, where AE and scripts keep what is no part of the project; AE
//! keeps what it does not know there. A file without such names is not touched.

use std::collections::{HashMap, HashSet};

use bae_model::{PrimPath, PrimTree, PrimType, Value};

use super::write::{children, string};
use crate::Interchange;
use crate::import::unique_name;

/// Where the list is, and its namespace.
const NAMESPACE: &str = "http://ns.bae/aep/1.0/";
const OPEN: &str = "<bae:paths>";
const CLOSE: &str = "</bae:paths>";

/// Where a prim is (`l37/effects/0`: the first effect of the layer with that id),
/// the name the user sees, and that of its path. (Another name there: another
/// prim, or one renamed in AE since.)
type Named = (String, String, String);

/// `file`, an `.aep` of `doc` ([`super::with_ids`]) that `back` was read from, with
/// the names of the paths of `doc` it would be opened without.
pub(super) fn keep(doc: &Interchange, back: &Interchange, file: Vec<u8>) -> Vec<u8> {
    let bare = without(file);
    let mut list = Vec::new();
    let theirs: HashMap<String, &PrimTree> = numbered(back).collect();
    for (id, ours) in numbered(doc) {
        if let Some(theirs) = theirs.get(&id) {
            compare(&id, ours, theirs, &mut list);
        }
    }
    if list.is_empty() {
        return bare;
    }
    let json = serde_json::to_string(&list).expect("texts");
    put(bare, &json)
}

/// The comps and layers of a project, by their ids in the file.
fn numbered(doc: &Interchange) -> impl Iterator<Item = (String, &PrimTree)> {
    let id = |t: &PrimTree, kind: &str| {
        let value = |k: &str| t.spec.attrs.get(k).and_then(|a| a.value.as_ref());
        match value("ae:id").or(value(bae_model::AE_ID)) {
            Some(Value::Int(id)) => Some(format!("{kind}{id}")),
            _ => None,
        }
    };
    children(&doc.prims, "comps").iter().flat_map(move |comp| {
        let layers = children(&comp.children, "layers").iter();
        let layers = layers.filter_map(move |l| Some((id(l, "l")?, l)));
        id(comp, "c").map(|id| (id, comp)).into_iter().chain(layers)
    })
}

/// Whether something in `t` may be random by where it is: an expression.
fn moves(t: &PrimTree) -> bool {
    t.spec.attrs.values().any(|a| a.expression.is_some()) || t.children.iter().any(moves)
}

/// Lists what of `ours`, at `place`, has another path in `theirs`: itself, its
/// effects, and what else has expressions.
fn compare(place: &str, ours: &PrimTree, theirs: &PrimTree, list: &mut Vec<Named>) {
    if ours.name != theirs.name
        && let Some(shown) = string(ours, "name")
        && Some(shown) == string(theirs, "name")
    {
        list.push((place.to_owned(), shown.to_owned(), ours.name.clone()));
    }
    for group in &ours.children {
        if group.name == "layers" {
            continue;
        }
        let there = children(&theirs.children, &group.name);
        if there.len() != group.children.len() {
            continue;
        }
        for (i, (a, b)) in group.children.iter().zip(there).enumerate() {
            let effect = a.spec.prim_type.as_ref() == Some(&PrimType::EFFECT);
            if effect || moves(a) {
                compare(&format!("{place}/{}/{i}", group.name), a, b, list);
            }
        }
    }
}

/// `doc` as it was read from `file`, with the names of its paths as [`keep`] left
/// them in the file.
pub(super) fn restore(doc: &mut Interchange, file: &[u8]) {
    let Some(list) = listed(file) else {
        return;
    };
    let names = list.into_iter();
    let names = names.filter(|(_, _, path)| bae_model::validate_name(path).is_ok());
    let mut names = Names {
        of: names
            .map(|(place, shown, path)| (place, (shown, path)))
            .collect(),
        lists: HashSet::new(),
        moved: HashMap::new(),
    };
    for place in names.of.keys() {
        let mut place = place.as_str();
        while let Some((list, _)) = place.rsplit_once('/') {
            names.lists.insert(list.to_owned());
            place = list.rsplit_once('/').map_or("", |(prim, _)| prim);
        }
    }
    if let Some(comps) = doc.prims.iter_mut().find(|t| t.name == "comps") {
        names.give(&mut comps.children, "/comps", "/comps", &Of::Ids("c"));
    }
    let moved = names.moved;
    if moved.is_empty() {
        return;
    }
    // (What refers to something in a renamed prim refers to it by its path too.)
    let to = |p: &PrimPath| {
        let mut above = Some(p.clone());
        while let Some(from) = above {
            if let Some(to) = moved.get(&from) {
                return p.reparent(&from, to);
            }
            above = from.parent();
        }
        None
    };
    doc.prims.iter_mut().for_each(|t| retarget(t, &to));
}

/// How the prims of a list are told apart: by their ids, or by their places in it.
enum Of {
    Ids(&'static str),
    Places(String),
}

struct Names {
    /// By where they are: the name shown, and that of the path.
    of: HashMap<String, (String, String)>,
    /// The lists with some of them.
    lists: HashSet<String>,
    /// What has another path now.
    moved: HashMap<PrimPath, PrimPath>,
}

impl Names {
    /// Gives `trees`, in what was `from` and is `to` now, their names, and what is in
    /// them.
    fn give(&mut self, trees: &mut [PrimTree], from: &str, to: &str, of: &Of) {
        let place = |i: usize, t: &PrimTree| match of {
            Of::Places(list) => Some(format!("{list}/{i}")),
            Of::Ids(kind) => match t.spec.attrs.get(bae_model::AE_ID)?.value {
                Some(Value::Int(id)) => Some(format!("{kind}{id}")),
                _ => None,
            },
        };
        let places = trees.iter().enumerate().map(|(i, t)| place(i, t));
        let places: Vec<_> = places.collect();
        let before: Vec<String> = trees.iter().map(|t| t.name.clone()).collect();
        let mut taken = HashSet::new();
        // First those that are listed: the others give way, as in the project.
        let mut others = Vec::new();
        for (i, t) in trees.iter_mut().enumerate() {
            let known = places[i].as_ref().and_then(|p| self.of.remove(p));
            let known = known.filter(|(shown, _)| string(t, "name") == Some(shown));
            match known {
                Some((_, path)) if taken.insert(path.clone()) => t.name = path,
                _ => others.push(i),
            }
        }
        for i in others {
            let name = unique_name(&trees[i].name, |n| taken.contains(n));
            taken.insert(name.clone());
            trees[i].name = name;
        }
        for ((t, was), place) in trees.iter_mut().zip(before).zip(places) {
            let (from, to) = (format!("{from}/{was}"), format!("{to}/{}", t.name));
            if from != to
                && let (Ok(from), Ok(to)) = (PrimPath::new(&from), PrimPath::new(&to))
            {
                self.moved.insert(from, to);
            }
            for group in &mut t.children {
                let of = match &place {
                    _ if group.name == "layers" => Of::Ids("l"),
                    Some(place) => Of::Places(format!("{place}/{}", group.name)),
                    None => continue,
                };
                if matches!(&of, Of::Places(list) if !self.lists.contains(list)) {
                    continue;
                }
                let (from, to) = (
                    format!("{from}/{}", group.name),
                    format!("{to}/{}", group.name),
                );
                self.give(&mut group.children, &from, &to, &of);
            }
        }
    }
}

fn retarget(t: &mut PrimTree, to: &impl Fn(&PrimPath) -> Option<PrimPath>) {
    for a in t.spec.attrs.values_mut() {
        let keys = a.keyframes.values_mut().map(|k| &mut k.value);
        for v in a.value.iter_mut().chain(keys) {
            if let Value::PrimRef(p) | Value::AssetRef(p) = v
                && let Some(now) = to(p)
            {
                *p = now;
            }
        }
    }
    t.children.iter_mut().for_each(|c| retarget(c, to));
}

/// Where the metadata after the file's body starts.
fn body_end(file: &[u8]) -> Option<usize> {
    let len = u32::from_be_bytes(file.get(4..8)?.try_into().ok()?) as usize;
    len.checked_add(8).filter(|end| *end <= file.len())
}

/// The list in `file`, if there is one.
fn listed(file: &[u8]) -> Option<Vec<Named>> {
    let xmp = std::str::from_utf8(&file[body_end(file)?..]).ok()?;
    let start = xmp.find(OPEN)? + OPEN.len();
    let end = start + xmp[start..].find(CLOSE)?;
    let text = xmp[start..end]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    serde_json::from_str(&text).ok()
}

/// `file` without a list.
fn without(mut file: Vec<u8>) -> Vec<u8> {
    let Some(body) = body_end(&file) else {
        return file;
    };
    let cut = std::str::from_utf8(&file[body..]).ok().and_then(|xmp| {
        let (open, close) = (xmp.find(OPEN)?, xmp.find(CLOSE)? + CLOSE.len());
        // (With what it stands in, when it is alone there, as BAE writes it.)
        let (before, after) = (&xmp[..open], &xmp[close..]);
        let alone = format!("<rdf:Description rdf:about=\"\" xmlns:bae=\"{NAMESPACE}\">");
        match before.ends_with(&alone) && after.starts_with("</rdf:Description>") {
            true => Some((open - alone.len(), close + "</rdf:Description>".len())),
            false => Some((open, close)),
        }
    });
    if let Some((from, to)) = cut {
        file.drain(body + from..body + to);
    }
    file
}

/// `file` with the list `json`.
fn put(mut file: Vec<u8>, json: &str) -> Vec<u8> {
    let Some(body) = body_end(&file) else {
        return file;
    };
    let text = json
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let part = format!(
        "<rdf:Description rdf:about=\"\" xmlns:bae=\"{NAMESPACE}\">{OPEN}{text}{CLOSE}</rdf:Description>"
    );
    let end = std::str::from_utf8(&file[body..])
        .ok()
        .and_then(|xmp| xmp.rfind("</rdf:RDF>"));
    match end {
        Some(at) => {
            let rest = file.split_off(body + at);
            file.extend(part.as_bytes());
            file.extend(rest);
        }
        None if file.len() == body => {
            let packet = format!(
                "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">{part}</rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
            );
            file.extend(packet.as_bytes());
        }
        // Something else is there: it stays.
        None => {}
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(xmp: &str) -> Vec<u8> {
        let mut file = b"RIFX\0\0\0\x04Egg!".to_vec();
        file.extend(xmp.as_bytes());
        file
    }

    #[test]
    fn a_list_is_put_into_what_is_there_and_taken_out_again() {
        let ae = "<?xpacket begin=\"\u{feff}\"?><x:xmpmeta><rdf:RDF><rdf:Description rdf:about=\"\"><a>1</a></rdf:Description></rdf:RDF></x:xmpmeta>  <?xpacket end=\"w\"?>";
        let json =
            r#"[["l3/effects/0","Snow (obsolete)","Snow__obsolete_"],["c1","A & <B>","A____B_"]]"#;
        for before in [ae, ""] {
            let with = put(file(before), json);
            let list = listed(&with).unwrap();
            assert_eq!(serde_json::to_string(&list).unwrap(), json);
            // Another one takes its place.
            let again = put(without(with.clone()), json);
            assert_eq!(again, with);
        }
        assert_eq!(without(put(file(ae), json)), file(ae));
        // As AE writes what it read: among its own.
        let theirs = format!(
            "<rdf:RDF><rdf:Description {NAMESPACE}><b/>{OPEN}[]{CLOSE}</rdf:Description></rdf:RDF>"
        );
        assert_eq!(
            without(file(&theirs)),
            file(&theirs.replace(&format!("{OPEN}[]{CLOSE}"), ""))
        );
        // Something that is no metadata is left alone.
        assert_eq!(put(file("abc"), json), file("abc"));
        assert!(listed(&file("abc")).is_none());
        assert!(listed(b"RIFX").is_none());
    }

    #[test]
    fn a_prim_with_another_name_now_keeps_the_path_it_has_by_it() {
        let named = |path: &str, name: &str, id: i64| {
            let mut t = PrimTree {
                name: path.into(),
                spec: bae_model::PrimSpec::def(PrimType::LAYER),
                children: Vec::new(),
            };
            let mut set = |k: &str, v| {
                let v = bae_model::AttrSpec::with_value(v);
                t.spec.attrs.insert(k.into(), v);
            };
            set("name", Value::String(name.into()));
            set(bae_model::AE_ID, Value::Int(id));
            t
        };
        let mut comp = named("Main", "Main", 1);
        let mut below = named("B", "B", 3);
        let up = PrimPath::new("/comps/Main/layers/A").unwrap();
        let up = bae_model::AttrSpec::with_value(Value::PrimRef(up));
        below.spec.attrs.insert("parent".into(), up);
        comp.children.push(PrimTree {
            name: "layers".into(),
            spec: Default::default(),
            children: vec![named("A", "A", 2), below, named("C", "C", 4)],
        });
        let mut doc = Interchange::new(crate::format::Generator {
            name: "test".into(),
            version: "1".into(),
        });
        doc.prims.push(PrimTree {
            name: "comps".into(),
            spec: Default::default(),
            children: vec![comp],
        });
        // (`B` was the path of the first; the third had another name.)
        let json = r#"[["l2","A","B"],["l4","Old","Older"],["l9","A","Gone"],["l3","B","/no/"]]"#;
        restore(&mut doc, &put(file(""), json));
        let layers = &doc.prims[0].children[0].children[0].children;
        let names: Vec<_> = layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["B", "B_2", "C"]);
        let up = layers[1].spec.attrs["parent"].value.clone();
        let is = PrimPath::new("/comps/Main/layers/B").unwrap();
        assert_eq!(up, Some(Value::PrimRef(is)));
    }
}

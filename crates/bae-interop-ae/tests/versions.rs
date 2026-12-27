//! Projects of an older After Effects (`tests/aep/ae18.aep.gz`: t1 as 18.1 has it) are
//! ones of AE 26 once they are written, not some of both (#2499).

use std::io::Read as _;
use std::path::Path;

use bae_interop_ae::{Interchange, aep, export};
use bae_model::{AttrSpec, PrimTree, Stage, Value};

fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep");
    let file = std::fs::File::open(dir.join(format!("{name}.aep.gz"))).unwrap();
    let mut bytes = Vec::new();
    let mut gz = flate2::read::GzDecoder::new(file);
    gz.read_to_end(&mut bytes).unwrap();
    bytes
}

/// Every chunk with the ones it is in, outermost first (`Fold/Item/Layr/ldta`).
fn chunks(data: &[u8], place: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let mut at = 0;
    while at + 8 <= data.len() {
        let len = u32::from_be_bytes(data[at + 4..at + 8].try_into().unwrap()) as usize;
        let inside = &data[at + 8..at + 8 + len];
        let name = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        match &data[at..at + 4] {
            b"LIST" if &inside[..4] != b"btdk" => {
                let place = format!("{place}{}/", name(&inside[..4]));
                out.push((place.clone(), Vec::new()));
                chunks(&inside[4..], &place, out);
            }
            tag => out.push((format!("{place}{}", name(tag)), inside.to_vec())),
        }
        at += 8 + len.next_multiple_of(2);
    }
    // After Effects leaves the byte after an odd length to the list around.
    assert!(at == data.len() || at == data.len() + 1);
}

fn all(file: &[u8]) -> Vec<(String, Vec<u8>)> {
    let len = u32::from_be_bytes(file[4..8].try_into().unwrap()) as usize;
    let mut out = Vec::new();
    chunks(&file[12..8 + len], "", &mut out);
    out
}

/// The data of every chunk `tag`.
fn of(file: &[u8], tag: &str) -> Vec<Vec<u8>> {
    let is = |place: &str| place.rsplit('/').next() == Some(tag);
    let chunks = all(file).into_iter();
    chunks.filter(|(p, _)| is(p)).map(|(_, d)| d).collect()
}

fn is_all_of_26(file: &[u8]) {
    assert_eq!(aep::older(file), None);
    assert_eq!(of(file, "head")[0][..2], [0, 0x61]);
    assert!(of(file, "ldta").iter().all(|d| d.len() == 164));
    let all = all(file);
    for (at, (place, _)) in all.iter().enumerate() {
        if place.ends_with("/blsi") {
            assert!(all[at + 1].0.ends_with("/tdbs/"), "{place}");
        }
        if place.ends_with("fipl") {
            assert!(all[at + 1].0.ends_with("fmpl"), "{place}");
        }
    }
}

/// `file` as BAE opens it.
fn opened(file: &[u8]) -> Interchange {
    let doc = aep::read_aep(file, "x.aep").unwrap();
    let mut stage = Stage::new();
    let path = Path::new("/nonexistent/x.aep");
    bae_interop_ae::open_document_into(&doc, path, &mut stage, &|_| None).unwrap();
    export::export(&stage, &Default::default())
}

fn comps(doc: &mut Interchange) -> &mut Vec<PrimTree> {
    let comps = doc.prims.iter_mut().find(|t| t.name == "comps");
    &mut comps.unwrap().children
}

fn rename(prim: &mut PrimTree, name: &str) {
    let name = AttrSpec::with_value(Value::String(name.into()));
    prim.spec.attrs.insert("name".into(), name);
}

/// A copy of `prim` without its place in a file.
fn copy(prim: &PrimTree, name: &str) -> PrimTree {
    let mut copy = prim.clone();
    copy.name = name.into();
    copy.spec.attrs.remove(bae_model::AE_ID);
    rename(&mut copy, name);
    copy
}

#[test]
fn an_older_project_is_one_of_26_with_all_that_is_in_it() {
    let (old, new) = (fixture("ae18"), fixture("t1"));
    assert_eq!(aep::older(&old).as_deref(), Some("18.1"));
    assert_eq!(aep::older(&new), None);
    assert_eq!(aep::current(&new), None);
    let current = aep::current(&old).unwrap();
    is_all_of_26(&current);
    assert_eq!(aep::current(&current), None);

    // What was taken out of t1 for it is back; the rest is as it was.
    let was = all(&new);
    let known = |(place, _): &&(String, Vec<u8>)| {
        // The colors of a source: AE writes them when it opens the file.
        let place = place.rsplit('/').next().unwrap();
        let colors = ["mcsp", "Mcsp", "ocsp", "hdrm", "pcms", "PwCs", "pdvc"];
        !colors.contains(&place) && !["Utf8", "ppSn", "head", "svap", "ldta"].contains(&place)
    };
    let is = all(&current);
    let (was, is): (Vec<_>, Vec<_>) = (
        was.iter().filter(known).collect(),
        is.iter().filter(known).collect(),
    );
    assert_eq!(was.len(), is.len());
    for (a, b) in was.iter().zip(&is) {
        assert_eq!(a, b);
    }
}

/// Before AE 23 the matte is the layer above: it is named in the file now.
#[test]
fn the_layer_above_is_the_matte() {
    let current = aep::current(&fixture("ae18")).unwrap();
    let mut above = None;
    let mut mattes = 0;
    for (place, data) in all(&current) {
        if place.ends_with("Item/") {
            above = None;
        } else if place.ends_with("/Layr/ldta") {
            let matte = u32::from_be_bytes(data[160..].try_into().unwrap());
            let expected = above.filter(|_| data[107] != 0).unwrap_or(0);
            assert_eq!(matte, expected);
            mattes += u32::from(matte != 0);
            above = Some(u32::from_be_bytes(data[..4].try_into().unwrap()));
        }
    }
    assert_eq!(mattes, 1);
}

/// Of issue #2499's table: nothing changed, a comp renamed, an empty comp added,
/// a layer added.
#[test]
fn what_is_changed_in_an_older_project_is_of_the_same_version_as_the_rest() {
    let old = fixture("ae18");
    let before = opened(&old);
    let changes: [fn(&mut Interchange); 4] = [
        |_| {},
        |doc| rename(&mut comps(doc)[0], "Renamed"),
        |doc| {
            let mut empty = copy(&comps(doc)[0], "BAE_Check");
            for list in &mut empty.children {
                list.children.clear();
            }
            comps(doc).push(empty);
        },
        |doc| {
            let comp = &mut comps(doc)[0];
            let layers = comp.children.iter_mut().find(|t| t.name == "layers");
            let layers = &mut layers.unwrap().children;
            let layer = copy(&layers[0], "Another");
            layers.insert(0, layer);
        },
    ];
    for (at, change) in changes.iter().enumerate() {
        let mut after = before.clone();
        change(&mut after);
        let after = aep::with_ids(after, Some((&before, &old)));
        let file = aep::encode_edits(&old, &before, &after, &|_: &str| None).unwrap();
        is_all_of_26(&file);
        assert_eq!(aep::missing(&after, &file, true), None, "change {at}");
        assert_eq!(file == aep::current(&old).unwrap(), at == 0);
    }
}

/// A file from before AE 15 is not put together from both: it is written anew
/// by who saves it.
#[test]
fn what_is_too_old_is_not_edited() {
    let mut old = fixture("ae18");
    let head = old.windows(4).position(|w| w == b"head").unwrap() + 8;
    old[head..head + 8].copy_from_slice(&[0, 0x58, 0, 1, 0x07, 0x30, 0x06, 0x01]);
    assert!(aep::older(&old).is_some());
    assert_eq!(aep::current(&old), None);
    let doc = aep::read_aep(&old, "x.aep").unwrap();
    assert!(aep::encode_edits(&old, &doc, &doc, &|_: &str| None).is_err());
}

//! Projects of an older After Effects (`tests/aep/ae18.aep.gz`: t1 as 18.1 has it) are
//! ones of AE 26 once they are written, not some of both (#2499).

use std::io::Read as _;
use std::path::Path;

use bae_interop_ae::aep::{Newer, NotThere, Older};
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

// ---------------------------------------------------------------- older copies

/// The names of the properties in `file` (`tdmn`), each with the ones it is in.
fn properties(file: &[u8]) -> Vec<String> {
    let names = all(file).into_iter();
    let names = names.filter(|(place, _)| place.ends_with("/tdmn"));
    names
        .map(|(_, d)| {
            String::from_utf8_lossy(&d)
                .trim_end_matches('\0')
                .to_owned()
        })
        .collect()
}

fn lost(what: &[Newer], lost: &[NotThere]) {
    for one in lost {
        assert!(what.contains(&one.what), "{one:?}");
        assert!(!one.place.is_empty());
    }
    for one in what {
        assert!(lost.iter().any(|l| l.what == *one), "{one:?}: {lost:?}");
    }
}

/// The version is another, nothing else of a project that has nothing newer in it, and
/// all of it is there when it is read again.
#[test]
fn a_copy_for_an_older_ae_has_all_of_the_project() {
    for name in ["t1", "t6", "t9", "t16"] {
        let file = fixture(name);
        let doc = aep::read_aep(&file, "x.aep").unwrap();
        for (to, version) in Older::ALL.into_iter().zip(["25.6", "24.6", "23.6"]) {
            let (copy, not_there) = aep::for_older(&file, to).unwrap();
            assert_eq!(not_there, [], "{name} {to:?}");
            assert_eq!(aep::older(&copy).as_deref(), Some(version));
            assert_eq!(aep::missing(&doc, &copy, true), None, "{name} {to:?}");
            let (was, is) = (properties(&file), properties(&copy));
            if to != Older::V23 {
                assert_eq!(is, was, "{name} {to:?}");
            }
            // Of 24: the color of shadows and what a light has for its environment.
            let new = |n: &str| {
                n == "ADBE Shadow Color"
                    || n.starts_with("ADBE Light Env Atom")
                    || n.starts_with("ADBE Light Backgd")
            };
            let known = |names: &[String]| {
                let known = names.iter().filter(|n| !new(n) && *n != "ADBE Group End");
                known.cloned().collect::<Vec<_>>()
            };
            assert_eq!(known(&is), known(&was), "{name} {to:?}");
            assert_eq!(
                is.iter().any(|n| new(n)),
                to != Older::V23 && was.iter().any(|n| new(n))
            );
            // And back: AE 26 opens it as one of an older version.
            is_all_of_26(&aep::current(&copy).unwrap());
        }
    }
}

/// What AE 26.2.1 leaves out of the copies it makes of `meshes`: Displacement and Invert
/// Slice for 25.x, the materials too for 24.x. The layers stay. For 23.x a layer of a kind
/// it does not know would keep it from opening the project: a shape layer is there.
#[test]
fn what_an_older_ae_does_not_know_of_meshes_is_left_out_and_said() {
    let file = fixture("meshes");
    let has = |copy: &[u8], name: &str| properties(copy).iter().any(|n| n.contains(name));
    let kinds = |copy: &[u8]| {
        let layers = all(copy).into_iter();
        let layers = layers.filter(|(place, _)| place.ends_with("/Layr/ldta"));
        layers.map(|(_, d)| d[131]).collect::<Vec<_>>()
    };
    let renderer = |copy: &[u8]| of(copy, "prin")[0][4..15].to_vec();
    assert!(kinds(&file).iter().all(|k| *k == 7));

    let (copy, not_there) = aep::for_older(&file, Older::V25).unwrap();
    assert!(!has(&copy, "Displacement") && !has(&copy, "InvertSlice") && has(&copy, "ADBE3D"));
    assert_eq!(kinds(&copy), kinds(&file));
    lost(&[Newer::InvertSlice, Newer::MeshKept], &not_there);

    let (copy, not_there) = aep::for_older(&file, Older::V24).unwrap();
    assert!(!has(&copy, "Displacement") && !has(&copy, "InvertSlice") && !has(&copy, "ADBE3D"));
    assert_eq!(kinds(&copy), kinds(&file));
    assert_eq!(renderer(&copy), b"ADBE Calder");
    let newer = [Newer::InvertSlice, Newer::Materials, Newer::MeshKept];
    lost(&newer, &not_there);

    let (copy, not_there) = aep::for_older(&file, Older::V23).unwrap();
    assert!(kinds(&copy).iter().all(|k| *k == 4));
    assert_eq!(kinds(&copy).len(), kinds(&file).len());
    assert_eq!(renderer(&copy), b"ADBE Escher");
    // What those layers had is not told besides.
    lost(&[Newer::Mesh, Newer::Advanced3d], &not_there);
    let doc = aep::read_aep(&file, "x.aep").unwrap();
    assert_eq!(aep::missing(&doc, &copy, true), None);
}

/// A 3D model nobody gave a name is told by its file's.
#[test]
fn a_model_is_an_empty_layer_before_24_and_told_by_its_file() {
    let file = fixture("model_layer");
    let (copy, not_there) = aep::for_older(&file, Older::V23).unwrap();
    lost(&[Newer::Model, Newer::Advanced3d], &not_there);
    let model = not_there.iter().find(|l| l.what == Newer::Model).unwrap();
    assert!(model.place.contains(".gl"), "{}", model.place);
    // The layer has the name now, as it has no source any more.
    let name = model.place.rsplit(" › ").next().unwrap();
    assert!(of(&copy, "Utf8").contains(&name.as_bytes().to_vec()));
    assert!(of(&copy, "sspc").iter().all(|s| s[112] == 0));
}

/// A text a comp publishes had another name in the layers that show the comp until 25,
/// and nothing about what can be edited of it until 24.
#[test]
fn published_texts_are_as_the_older_ae_has_them() {
    let file = fixture("t13");
    let count = |copy: &[u8], name: &str| properties(copy).iter().filter(|n| *n == name).count();
    let of_layers = count(&file, "ADBE EP Text Document");
    assert!(of_layers > 0 && !of(&file, "CTov").is_empty());
    for to in Older::ALL {
        let (copy, _) = aep::for_older(&file, to).unwrap();
        let renamed = to <= Older::V24;
        let (new, old) = if renamed {
            (0, of_layers)
        } else {
            (of_layers, 0)
        };
        assert_eq!(count(&copy, "ADBE EP Text Document"), new);
        let texts = count(&file, "ADBE Text Document");
        assert_eq!(count(&copy, "ADBE Text Document"), texts + old);
        assert_eq!(of(&copy, "CTov").is_empty(), to == Older::V23);
    }
}

/// Until 25 a movie does not say its own colors: Rec.709 Gamma 2.4 is assigned to it, as
/// AE 26.2.1 does. What has a profile, and a solid, stay.
#[test]
fn movies_are_rec_709_before_25() {
    let file = fixture("t3");
    let said = |copy: &[u8]| {
        let texts = of(copy, "Utf8").into_iter();
        let texts = texts.filter_map(|t| String::from_utf8(t).ok());
        texts
            .filter(|t| t.contains("baseProfileType"))
            .map(|t| {
                (
                    t.contains("\"baseProfileType\":1"),
                    t.contains("Rec.709 Gamma 2.4"),
                )
            })
            .collect::<Vec<_>>()
    };
    let movies = said(&file).iter().filter(|(movie, _)| *movie).count();
    assert!(movies > 0);
    let (copy, _) = aep::for_older(&file, Older::V25).unwrap();
    assert_eq!(of(&copy, "CLRS"), of(&file, "CLRS"));
    assert_eq!(said(&copy), said(&file));
    for to in [Older::V24, Older::V23] {
        let (copy, _) = aep::for_older(&file, to).unwrap();
        assert!(of(&copy, "hdrm").is_empty());
        assert!(said(&copy).iter().all(|(movie, _)| !movie));
        assert!(said(&copy).iter().any(|(_, rec709)| *rec709));
        assert_eq!(of(&copy, "dcui"), of(&file, "dcui"));
    }
}

/// `BAE_VERSIONS=<folder>`: each `.aep` in it as BAE makes one of another version of it,
/// into `out` there: `x.26.aep` of an older one, `x.25.aep`, `x.24.aep` and `x.23.aep` of
/// one of 26. To open in After Effects, and to compare with the copies it makes.
#[test]
fn versions_of_the_projects_in_a_folder() {
    let Ok(folder) = std::env::var("BAE_VERSIONS") else {
        return;
    };
    let out = Path::new(&folder).join("out");
    std::fs::create_dir_all(&out).unwrap();
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "aep") {
            continue;
        }
        let file = std::fs::read(&path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let write = |version: &str, bytes: &[u8]| {
            std::fs::write(out.join(format!("{name}.{version}.aep")), bytes).unwrap();
        };
        match (aep::older(&file), aep::current(&file)) {
            (Some(version), Some(current)) => {
                println!("{name}: of {version}");
                write("26", &current);
            }
            (Some(version), None) => println!("{name}: of {version}, too old"),
            (None, _) => {
                for to in Older::ALL {
                    let (copy, lost) = aep::for_older(&file, to).unwrap();
                    println!("{name} for {}: {lost:?}", to.name());
                    write(&to.name()[..2], &copy);
                }
            }
        }
    }
}

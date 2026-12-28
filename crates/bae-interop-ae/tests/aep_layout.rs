//! A new `.aep` from BAE (`aep::encode`) stores what it writes the way After
//! Effects 26.2.1 does: each project made in AE (`tests/aep/tN.aep.gz`) is
//! opened in BAE, written again, and every property stream in BAE's file is
//! compared with AE's stream for the same property, field by field. Reading
//! BAE's own file back would not do: BAE's reader followed the writer, and
//! AE called files damaged or never finished opening them (#1087).
//!
//! Compared: what decides how AE reads a stream (`tdb4` dimensions, kind
//! and static byte, the spatial and point bytes 7 and 79; the `cdat` size;
//! every field of a keyframe list's `lhd3` and its data size; a path key's
//! interpolation and flags; a path's point lists; a text path's mask), and
//! the project's workspace chunks. Not compared: the rest of `tdb4`, which
//! AE fills from its own definitions or keeps as interface state (the last
//! interpolation used, menu kinds), and properties only one side wrote (AE
//! leaves out some at their defaults). Opening these files in AE 26.2.1 and
//! reading them back (tools/ae/aep_check) gave the original projects'
//! comps, layers, values, keys and expressions.

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::Path;

use bae_interop_ae::{aep, export};
use bae_model::Stage;

struct Node<'a> {
    id: [u8; 4],
    /// A list's type (`None`: a leaf).
    kind: Option<[u8; 4]>,
    data: &'a [u8],
    children: Vec<Node<'a>>,
}

fn parse(b: &[u8]) -> Vec<Node<'_>> {
    let mut out = vec![];
    let mut at = 0;
    while at + 8 <= b.len() {
        let id: [u8; 4] = b[at..at + 4].try_into().unwrap();
        let size = u32::from_be_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..at + 8 + size];
        // A text document's `btdk` holds its own encoding, not chunks.
        if &id == b"LIST" && &body[..4] != b"btdk" {
            out.push(Node {
                id,
                kind: Some(body[..4].try_into().unwrap()),
                data: body,
                children: parse(&body[4..]),
            });
        } else {
            out.push(Node {
                id,
                kind: None,
                data: body,
                children: vec![],
            });
        }
        at += 8 + size + (size & 1);
    }
    out
}

fn child<'n, 'a>(n: &'n Node<'a>, id: &[u8; 4]) -> Option<&'n Node<'a>> {
    n.children.iter().find(|c| &c.id == id && c.kind.is_none())
}

fn list<'n, 'a>(n: &'n Node<'a>, kind: &[u8; 4]) -> Option<&'n Node<'a>> {
    n.children.iter().find(|c| c.kind == Some(*kind))
}

fn words(b: &[u8]) -> Vec<u32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_be_bytes(*w))
        .collect()
}

fn utf8(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').to_owned()
}

/// An effect parameter's `tdb4` bytes 8–11, 59, 60 and slider range bits.
type EffectLook = ([u8; 6], Option<(u64, u64)>);

/// One property stream, as the fields compared.
#[derive(Clone, Debug, PartialEq)]
struct Stream {
    /// `tdb4` bytes 3, 5, 7 and 79.
    info: [u8; 4],
    cdat: Option<usize>,
    /// The keyframe list: `lhd3` fields 2–7 and the data's size.
    keys: Option<(Vec<u32>, usize)>,
    /// A path's keys: each one's interpolation and flags (bytes 4–7).
    key_heads: Vec<[u8; 4]>,
    /// A path's point lists: count, size and alignment of each.
    points: Vec<[u32; 3]>,
    /// A path's vertex tensions (`omtn`, RotoBezier only): their size.
    tensions: Vec<usize>,
    /// Keys run forward in layer time (on a reversed layer, backwards in
    /// comp time).
    keys_in_order: bool,
    /// A text path's mask, by its place among the layer's masks (AE's ids
    /// are its own; BAE numbers the masks in order).
    text_path: Option<usize>,
    /// It has a valid range (`tdum`, `tduM`): without one, where AE keeps
    /// one, AE does not open the project ("file data is missing").
    range: bool,
    /// An effect parameter: `tdb4` bytes 8–11, 59 and 60 (they differ by
    /// the parameter's kind) and its slider's range (`tdum`, `tduM`).
    effect: Option<EffectLook>,
}

fn stream(tdbs: &Node<'_>, outer: &Node<'_>, masks: &[u32]) -> Stream {
    let tdb4 = child(tdbs, b"tdb4").map_or(&[][..], |c| c.data);
    let byte = |i: usize| tdb4.get(i).copied().unwrap_or(0);
    let keys = list(tdbs, b"list").map(|l| {
        let header = words(child(l, b"lhd3").unwrap().data);
        let data = child(l, b"ldat").map_or(&[][..], |d| d.data);
        (header[2..8].to_vec(), data)
    });
    let key_heads = match &keys {
        Some((h, data)) if h[2] == 64 => data
            .as_chunks::<64>()
            .0
            .iter()
            .map(|r| r[4..8].try_into().unwrap())
            .collect(),
        _ => vec![],
    };
    let points = list(outer, b"omks").map_or(vec![], |o| {
        o.children
            .iter()
            .filter(|s| s.kind == Some(*b"shap"))
            .filter_map(|s| list(s, b"list"))
            .map(|l| {
                let h = words(child(l, b"lhd3").unwrap().data);
                [h[2], h[4], h[5]]
            })
            .collect()
    });
    let tensions = list(outer, b"omks").map_or(vec![], |o| {
        o.children
            .iter()
            .filter(|s| s.kind == Some(*b"shap"))
            .map(|s| child(s, b"omtn").map_or(0, |t| t.data.len()))
            .collect()
    });
    let keys_in_order = keys.as_ref().is_none_or(|(h, data)| {
        let ticks: Vec<i32> = data
            .chunks(h[2].max(1) as usize)
            .map(|r| i32::from_be_bytes(r[..4].try_into().unwrap()))
            .collect();
        ticks.is_sorted()
    });
    Stream {
        info: [byte(3), byte(5), byte(7), byte(79)],
        cdat: child(tdbs, b"cdat").map(|c| c.data.len()),
        keys: keys.map(|(h, d)| (h, d.len())),
        key_heads,
        points,
        tensions,
        keys_in_order,
        text_path: child(tdbs, b"tdli").map(|c| {
            let id = words(c.data)[0];
            masks.iter().position(|&m| m == id).map_or(0, |i| i + 1)
        }),
        range: child(tdbs, b"tdum").is_some(),
        effect: None,
    }
}

/// Every property stream by its place: comp name, layer number, then the
/// matchNames down to it (with the occurrence among equal siblings).
fn streams(nodes: &[Node<'_>], path: &str, masks: &[u32], out: &mut BTreeMap<String, Stream>) {
    let mut name: Option<String> = None;
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut layers = 0;
    let mut hidden = 0;
    for n in nodes {
        if &n.id == b"tdmn" {
            name = Some(utf8(n.data));
            continue;
        }
        let Some(kind) = n.kind else {
            continue;
        };
        let segment = match (&kind, name.take()) {
            (_, Some(mn)) => {
                let count = seen.entry(mn.clone()).or_default();
                *count += 1;
                format!("{mn}#{count}")
            }
            (b"Layr", None) => {
                layers += 1;
                format!("layer {layers}")
            }
            // The default camera, side and custom views, the marker layer.
            (b"DLay" | b"SLay" | b"CLay" | b"SecL", None) => {
                hidden += 1;
                format!("hidden {hidden}")
            }
            (b"Item", None) if child(n, b"cdta").is_some() => {
                format!(
                    "comp {}",
                    child(n, b"Utf8").map_or(String::new(), |u| utf8(u.data))
                )
            }
            _ => String::new(),
        };
        let here = if segment.is_empty() {
            path.to_owned()
        } else {
            format!("{path}/{segment}")
        };
        let layer_masks;
        let masks = if &kind == b"Layr" {
            layer_masks = mask_ids(n);
            &layer_masks
        } else {
            masks
        };
        if !segment.is_empty() {
            match &kind {
                b"tdbs" => {
                    let mut s = stream(n, n, masks);
                    if here.contains("ADBE Effect Parade/") {
                        let tdb4 = child(n, b"tdb4").map_or(&[0; 124][..], |c| c.data);
                        let range = child(n, b"tdum").zip(child(n, b"tduM")).map(|(lo, hi)| {
                            let f = |c: &Node<'_>| u64::from_be_bytes(c.data.try_into().unwrap());
                            (f(lo), f(hi))
                        });
                        let mut look = [0; 6];
                        look[..4].copy_from_slice(&tdb4[8..12]);
                        look[4..].copy_from_slice(&tdb4[59..61]);
                        s.effect = Some((look, range));
                    }
                    out.insert(here.clone(), s);
                }
                b"om-s" | b"otst" | b"mrst" | b"btds" | b"GCst" => {
                    if let Some(t) = list(n, b"tdbs") {
                        out.insert(here.clone(), stream(t, n, masks));
                    }
                }
                _ => {}
            }
        }
        streams(&n.children, &here, masks, out);
    }
}

/// A layer's masks' ids (`mkif`), in order.
fn mask_ids(layer: &Node<'_>) -> Vec<u32> {
    let mut out = vec![];
    for c in &layer.children {
        if &c.id == b"mkif" && c.kind.is_none() {
            out.push(words(&c.data[8..12])[0]);
        }
        out.extend(mask_ids(c));
    }
    out
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/aep/{name}.aep.gz"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// The project made in AE, opened in BAE and written as a new `.aep`.
fn written_by_bae(name: &str, ae: &[u8]) -> Vec<u8> {
    let file = Path::new("/nonexistent").join(format!("{name}.aep"));
    let doc = bae_interop_ae::read_project_bytes(&file, ae).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_document_into(&doc, &file, &mut stage, &|_| None).unwrap();
    let defs = aep::effect_definitions(ae).unwrap();
    let lookup = |m: &str| defs.get(m).cloned();
    aep::encode(&export::export(&stage, &Default::default()), &lookup).unwrap()
}

/// Each effect's parameters as listed in a project (`parT`, in the project's
/// definitions, `EfdG`, or an instance): matchName, kind and a popup's item
/// count, by the effect's matchName (the first full list found).
fn param_lists(nodes: &[Node<'_>], out: &mut BTreeMap<String, Vec<(String, u8, u16)>>) {
    let mut effect = None;
    for n in nodes {
        if &n.id == b"tdmn" {
            effect = Some(utf8(n.data));
        } else if n.kind == Some(*b"sspc")
            && let (Some(mn), Some(part)) = (&effect, list(n, b"parT"))
        {
            let mut params = vec![];
            for c in &part.children {
                if &c.id == b"tdmn" {
                    params.push((utf8(c.data), 0, 0));
                } else if &c.id == b"pard"
                    && let Some(last) = params.last_mut()
                {
                    last.1 = c.data[15];
                    if last.1 == 7 {
                        last.2 = u16::from_be_bytes([c.data[60], c.data[61]]);
                    }
                }
            }
            if !params.is_empty() {
                out.entry(mn.clone()).or_insert(params);
            }
        }
        param_lists(&n.children, out);
    }
}

fn top(b: &[u8]) -> Vec<Node<'_>> {
    assert_eq!(&b[..4], b"RIFX");
    assert_eq!(&b[8..12], b"Egg!");
    // AE appends its XMP metadata after the RIFX.
    let size = u32::from_be_bytes(b[4..8].try_into().unwrap()) as usize;
    parse(&b[12..8 + size])
}

/// The workspace after the root folder: `wsns` (the name's length), `wsnm`
/// (UTF-16LE), `Utf8`. AE says a project without `wsnm` is damaged.
fn workspace(nodes: &[Node<'_>]) -> String {
    let fold = nodes
        .iter()
        .position(|n| n.kind == Some(*b"Fold"))
        .expect("root folder");
    let [wsns, wsnm, name] = &nodes[fold + 1..fold + 4] else {
        panic!("nothing after the root folder")
    };
    assert_eq!((&wsns.id, &wsnm.id, &name.id), (b"wsns", b"wsnm", b"Utf8"));
    assert_eq!(
        usize::from(u16::from_be_bytes(wsns.data.try_into().unwrap())),
        wsnm.data.len()
    );
    let name = utf8(name.data);
    let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(wsnm.data, utf16.as_slice());
    name
}

/// Compares BAE's streams with AE's; returns how many were compared.
fn compare(name: &str) -> (usize, BTreeMap<String, Stream>) {
    let ae_bytes = fixture(name);
    let bae_bytes = written_by_bae(name, &ae_bytes);
    let (ae, bae) = (top(&ae_bytes), top(&bae_bytes));
    workspace(&ae);
    assert_eq!(workspace(&bae), "Default");
    let mut theirs = BTreeMap::new();
    streams(&ae, "", &[], &mut theirs);
    let mut ours = BTreeMap::new();
    streams(&bae, "", &[], &mut ours);
    let mut compared = 0;
    let mut errors = vec![];
    for (path, s) in &ours {
        let Some(t) = theirs.get(path) else {
            continue;
        };
        compared += 1;
        // AE sets byte 79 of two shape layers' anchor points (t10, t16) to 7
        // instead of 1, for reasons not known; they read back the same.
        let t = &Stream {
            info: if t.info[3] == 7 && s.info[3] == 1 {
                [t.info[0], t.info[1], t.info[2], 1]
            } else {
                t.info
            },
            // AE does not mind a range it has no use for.
            range: t.range || s.range,
            ..t.clone()
        };
        if s != t {
            errors.push(format!("{path}\n  AE  {t:?}\n  BAE {s:?}"));
        }
    }
    assert!(errors.is_empty(), "{name}:\n{}", errors.join("\n"));
    (compared, ours)
}

#[test]
fn text_animators_and_selectors_are_laid_out_as_ae() {
    for name in ["t7", "t20"] {
        let (compared, ours) = compare(name);
        assert!(compared >= 10, "{name}: {compared} streams compared");
        assert!(
            ours.keys().any(|p| p.contains("ADBE Text Position 3D")),
            "{name}"
        );
    }
}

#[test]
fn keyed_paths_and_shapes_are_laid_out_as_ae() {
    // t8: the path whose 16-byte keys AE never finished reading.
    let (compared, ours) = compare("t8");
    assert!(compared >= 30, "{compared} streams compared");
    assert!(
        ours.values()
            .any(|s| s.keys.as_ref().is_some_and(|(h, _)| h[2] == 64) && !s.key_heads.is_empty()),
        "no keyed path"
    );
}

#[test]
fn masks_text_paths_and_text_options_are_laid_out_as_ae() {
    let (_, ours) = compare("t12");
    assert_eq!(ours.values().filter(|s| s.text_path.is_some()).count(), 3);
    let (_, ours) = compare("t18");
    assert!(ours.keys().any(|p| p.contains("ADBE Text Render Order")));
    compare("t19");
}

/// t21 (build_t21.jsx): every point of a shape and a text animator, set
/// away from its default, and keyed points and paths.
#[test]
fn points_are_spatial_as_in_ae() {
    let (compared, ours) = compare("t21");
    assert!(compared >= 12, "{compared} streams compared");
    for mn in [
        "ADBE Vector Anchor",
        "ADBE Vector Position",
        "ADBE Vector Rect Position",
        "ADBE Vector Ellipse Position",
        "ADBE Vector Star Position",
        "ADBE Vector Repeater Anchor",
        "ADBE Vector Repeater Position",
        "ADBE Vector Grad Start Pt",
        "ADBE Vector Grad End Pt",
        "ADBE Text Anchor Point 3D",
        "ADBE Text Position 3D",
    ] {
        let (path, s) = ours
            .iter()
            .find(|(p, _)| p.contains(&format!("/{mn}#")))
            .unwrap_or_else(|| panic!("{mn} not written"));
        assert_eq!(s.info[1] & 0x08, 0x08, "{path} not spatial");
    }
}

/// shape_items (build_shape_items.jsx): every property of every shape path,
/// paint and path operation, set and with keyframes.
#[test]
fn every_shape_item_is_laid_out_as_ae() {
    let (compared, ours) = compare("shape_items");
    assert!(compared >= 200, "{compared} streams compared");
    for mn in ["ADBE Vector Twist Center", "ADBE Vector Wiggler Position"] {
        let spatial = |p: &str, s: &Stream| p.contains(mn) && s.info[1] & 0x08 != 0;
        assert_eq!(ours.iter().filter(|(p, s)| spatial(p, s)).count(), 2);
    }
}

/// eyes (build_eyes.jsx): the eye of every shape group and item, text
/// animator and selector, off in one comp or the other, is read, and written
/// where AE has it.
#[test]
fn eyes_of_shape_items_and_text_animators_are_kept() {
    let ae = fixture("eyes");
    let off = |bytes: &[u8]| {
        let file = Path::new("/nonexistent/eyes.aep");
        let doc = bae_interop_ae::read_project_bytes(file, bytes).unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, file, &mut stage, &|_| None).unwrap();
        let mut off: Vec<String> = stage
            .traverse()
            .into_iter()
            .filter(|p| {
                let view = stage.prim(p).unwrap();
                view.value("enabled") == Some(&bae_model::Value::Bool(false))
            })
            .map(|p| p.to_string())
            .collect();
        off.sort_unstable();
        off
    };
    let read = off(&ae);
    assert_eq!(read.len(), 25, "{read:?}");
    assert_eq!(off(&written_by_bae("eyes", &ae)), read);
    compare("eyes");
}

/// The header, the number of points and the feather points of every path
/// below, sorted.
fn path_records<'a>(nodes: &[Node<'a>], out: &mut Vec<[&'a [u8]; 3]>) {
    for n in nodes {
        if n.kind == Some(*b"shap") {
            let points = list(n, b"list").and_then(|l| child(l, b"lhd3"));
            let of = |id| child(n, id).map_or(&[][..], |c| c.data);
            out.push([
                of(b"shph"),
                points.map_or(&[][..], |c| &c.data[8..12]),
                of(b"fth5"),
            ]);
        }
        path_records(&n.children, out);
    }
    out.sort_unstable();
}

/// Fields 2 to 7 of every record list's header (`lhd3`).
fn list_headers(nodes: &[Node<'_>], out: &mut Vec<Vec<u32>>) {
    for n in nodes {
        if n.id == *b"lhd3" {
            out.push(words(&n.data[8..32]));
        }
        list_headers(&n.children, out);
    }
}

/// long_lists (build_long_lists.jsx): a list's header has room for as many
/// keyframes or path points as there are. AE does not open a file with less.
#[test]
fn long_lists_are_laid_out_as_ae() {
    let (compared, _) = compare("long_lists");
    assert!(compared >= 6, "{compared} streams compared");
    let theirs = fixture("long_lists");
    let mut lists = vec![];
    list_headers(&top(&written_by_bae("long_lists", &theirs)), &mut lists);
    let counts: Vec<u32> = lists.iter().map(|h| h[0]).collect();
    for n in [40, 6, 9, 13, 900, 7, 30] {
        assert!(counts.contains(&n), "{n}: {counts:?}");
    }
    for h in lists {
        assert!(h[5] >= h[0] && h[5] == h[1] * h[3], "{h:?}");
    }
}

/// paths (build_paths.jsx): a path without vertices and masks with
/// variable-width feather.
#[test]
fn empty_paths_and_variable_feather_are_laid_out_as_ae() {
    compare("paths");
    let theirs = fixture("paths");
    let ours = written_by_bae("paths", &theirs);
    let (mut ae, mut bae) = (vec![], vec![]);
    path_records(&top(&theirs), &mut ae);
    path_records(&top(&ours), &mut bae);
    assert_eq!(ae.iter().filter(|[_, n, _]| n == &[0; 4]).count(), 1);
    assert_eq!(ae.iter().filter(|[.., f]| !f.is_empty()).count(), 7);
    assert_eq!(ae, bae);
}

/// BAE's files of before 0.2 said there was room for 4 keyframes, or 12
/// points of a path, however many there were, and gave a plug-in's sliders
/// no range; AE does not open them. Saved again they have both. What AE
/// wrote stays as it is.
#[test]
fn what_old_versions_left_out_is_mended() {
    use bae_interop_ae::aep::mended;
    let theirs = fixture("long_lists");
    let written = written_by_bae("long_lists", &theirs);
    let mut old = written.clone();
    let heads: Vec<usize> = (0..old.len() - 40)
        .filter(|&i| old[i..].starts_with(b"lhd3\0\0\0\x34\0\xd0\x0b\xee"))
        .collect();
    let mut without = 0;
    for at in heads {
        let head = &mut old[at + 8..at + 60];
        let [count, _, size, step, ..] = words(&head[8..32])[..] else {
            panic!("short header");
        };
        let groups = if size == 8 { 3 } else { 1 };
        if count > groups * step {
            head[12..16].copy_from_slice(&groups.to_be_bytes());
            head[28..32].copy_from_slice(&(groups * step).to_be_bytes());
            without += 1;
        }
    }
    assert!(without >= 7, "{without}");
    assert!(mended(&old).unwrap() == written, "not as it is written now");
    assert!(mended(&written).is_none());

    // A slider's stream without its range.
    let chunk = |id: &[u8; 4], data: &[u8]| {
        let mut out = [&id[..], &(data.len() as u32).to_be_bytes(), data].concat();
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    let list = |kind: &[u8; 4], of: &[Vec<u8>]| chunk(b"LIST", &[&kind[..], &of.concat()].concat());
    let effect = |kind: u8, stream: &[Vec<u8>]| {
        let mut pard = [0; 148];
        pard[15] = kind;
        let name = chunk(b"tdmn", b"Test-0001\0");
        let part = list(b"parT", &[name.clone(), chunk(b"pard", &pard)]);
        let after = chunk(b"odd ", &[1, 2, 3]);
        let group = list(b"tdgp", &[name, list(b"tdbs", stream), after]);
        chunk(
            b"RIFX",
            &[&b"Egg!"[..], &list(b"sspc", &[part, group])].concat(),
        )
    };
    let value = chunk(b"cdat", &250f64.to_be_bytes());
    let (min, max) = (
        chunk(b"tdum", &0f64.to_be_bytes()),
        chunk(b"tduM", &250f64.to_be_bytes()),
    );
    let whole = effect(10, &[value.clone(), min, max]);
    assert_eq!(mended(&whole), None);
    let without = [value];
    assert_eq!(mended(&effect(10, &without)), Some(whole));
    // Not one: an angle.
    assert_eq!(mended(&effect(3, &without)), None);
    // In a damaged file: some bytes after the last chunk, which one more would
    // be out of step with.
    let [value] = without;
    let damaged = effect(10, &[value, vec![0; 4]]);
    assert_eq!(mended(&damaged), None);

    // An effect's data with nothing in it (AE ends at Colorama's): AE's is that
    // of a new effect without it.
    let group = |of: &[Vec<u8>]| {
        let all = list(b"sspc", &[list(b"tdgp", of)]);
        chunk(b"RIFX", &[&b"Egg!"[..], &all].concat())
    };
    let other = |name: &[u8]| {
        [
            chunk(b"tdmn", name),
            list(b"tdbs", &[chunk(b"odd ", &[1, 2, 3])]),
        ]
        .concat()
    };
    let (before, after) = (other(b"APC Colorama-0010\0"), other(b"APC Colorama-0038\0"));
    let data = |value: &[u8]| {
        let name = chunk(b"tdmn", b"APC Colorama-0012\0");
        let value = [list(b"tdbs", &[]), chunk(b"aRbp", value)];
        [name, list(b"aRbs", &value)].concat()
    };
    let rest = group(&[before.clone(), after.clone()]);
    let empty = group(&[before.clone(), data(&[]), after.clone()]);
    assert_eq!(mended(&empty), Some(rest));
    assert_eq!(mended(&group(&[before, data(&[1, 2]), after])), None);

    // The sliders of an obsolete effect of a kind AE does not have them in: it
    // would reset the effect. Whole numbers stay whole.
    let slider = |name: &[u8], pard: &[u8]| {
        let part = [chunk(b"tdmn", name), chunk(b"pard", pard)];
        let all = list(b"sspc", &[list(b"parT", &part)]);
        chunk(b"RIFX", &[&b"Egg!"[..], &all].concat())
    };
    let mut old = [0; 148];
    old[15] = 10;
    old[56..64].copy_from_slice(&3f64.to_be_bytes());
    for (at, v) in [(104, 0f32), (108, 300.), (112, 1.), (116, 127.), (120, 3.)] {
        old[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }
    old[125] = 1;
    let of_kind = |kind: u8, one: i32| {
        let mut new = [0; 148];
        new[15] = kind;
        for (at, v) in [
            (56, 3),
            (124, 0),
            (128, 300),
            (132, 1),
            (136, 127),
            (140, 3),
        ] {
            new[at..at + 4].copy_from_slice(&(v * one).to_be_bytes());
        }
        if kind == 2 {
            new[145] = 1;
        }
        new
    };
    for (name, new) in [
        (&b"ADBE Box Blur-0001\0"[..], of_kind(2, 65536)),
        (b"ADBE Box Blur-0002\0", of_kind(1, 1)),
    ] {
        assert_eq!(mended(&slider(name, &old)), Some(slider(name, &new)));
        assert_eq!(mended(&slider(name, &new)), None);
    }
    assert_eq!(mended(&slider(b"ADBE Exposure-0003\0", &old)), None);

    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep");
    let mut aes = 0;
    for entry in std::fs::read_dir(fixtures).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if let Some(name) = name.strip_suffix(".aep.gz") {
            let file = fixture(name);
            // Also `essential_groups`: BAE made its texts, and AE, which saved
            // it since, kept their numbers.
            assert!(mended(&file).is_none(), "{name}");
            aes += 1;
        }
    }
    assert!(aes >= 40, "{aes}");
}

/// `raw` without the streams of the parameters `names`.
fn without(raw: &[u8], names: &[&str]) -> Vec<u8> {
    let (mut out, mut at, mut dropped) = (Vec::new(), 0, false);
    while at + 8 <= raw.len() {
        let len = words(&raw[at + 4..at + 8])[0] as usize;
        let end = (at + 8 + len.next_multiple_of(2)).min(raw.len());
        let (id, data) = (&raw[at..at + 4], &raw[at + 8..at + 8 + len]);
        let is_stream = raw.get(end..end + 4) == Some(b"LIST");
        let name = data.split(|b| *b == 0).next().unwrap_or_default();
        if id == b"tdmn" && is_stream && names.iter().any(|n| n.as_bytes() == name) {
            dropped = true;
        } else if !std::mem::take(&mut dropped) {
            if id == b"LIST" && !data.starts_with(b"btdk") {
                let inside = [&data[..4], &without(&data[4..], names)].concat();
                out.extend_from_slice(id);
                out.extend_from_slice(&(inside.len() as u32).to_be_bytes());
                out.extend(inside);
            } else {
                out.extend_from_slice(&raw[at..end]);
            }
        }
        at = end;
    }
    out
}

/// Until 0.2.2 a layer parameter nobody had touched was left out, and AE has none then
/// where the effect starts on its own layer: Displacement Map, Audio Waveform. Such a file
/// is known by that, for AE writes them all.
#[test]
fn layer_parameters_old_versions_left_out_are_mended() {
    use bae_interop_ae::aep::mended;
    let names = [
        "ADBE Displacement Map-0001",
        "ADBE AudWave-0001",
        "ADBE Layer Control-0001",
    ];
    let written = written_by_bae("t36", &fixture("t36"));
    let size = 12 + words(&written[4..8])[0] as usize - 4;
    let inside = without(&written[12..size], &names);
    let head = (inside.len() as u32 + 4).to_be_bytes();
    let old = [
        &written[..4],
        &head,
        &written[8..12],
        &inside,
        &written[size..],
    ]
    .concat();
    assert!(old.len() + 3 * 250 <= written.len(), "nothing left out");
    assert!(mended(&old).unwrap() == written, "not as it is written now");
    assert!(mended(&written).is_none());
}

/// Of each layer in `file`: whether it is one of those (its type at byte
/// 131), and where its switches are.
fn switches(file: &[u8], nodes: &[Node<'_>], out: &mut Vec<(bool, usize)>) {
    for n in nodes {
        switches(file, &n.children, out);
        if n.kind != Some(*b"Layr") {
            continue;
        }
        let record = n.children.iter().find(|c| &c.id == b"ldta").unwrap();
        let at = record.data.as_ptr() as usize - file.as_ptr() as usize;
        out.push((matches!(record.data[131], 3 | 4 | 7), at + 39));
    }
}

/// Continuously Rasterize is always on for text, shape and parametric mesh
/// layers: AE lets no one turn it off, and draws no shape without it. BAE wrote
/// its own switch, off in all it made, up to 0.2.0; those files have it when
/// saved again.
#[test]
fn shapes_and_texts_are_always_rasterised() {
    use bae_interop_ae::aep::mended;
    use bae_model::{PrimTree, PrimType};
    let layers = |file: &[u8]| {
        let mut out = vec![];
        switches(file, &top(file), &mut out);
        out
    };
    fn turn_off(trees: &mut [PrimTree]) {
        for t in trees {
            if t.spec.prim_type.as_ref() == Some(&PrimType::LAYER) {
                t.spec.attrs.remove("collapse_transformation");
            }
            turn_off(&mut t.children);
        }
    }
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep");
    let (mut vectors, mut others) = (0, 0);
    for entry in std::fs::read_dir(fixtures).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let Some(name) = name.strip_suffix(".aep.gz") else {
            continue;
        };
        let theirs = fixture(name);
        for (vector, at) in layers(&theirs) {
            assert!(!vector || theirs[at] & 0x80 != 0, "{name}: AE's own");
        }
        // The same as BAE makes such layers: without the switch.
        let file = Path::new("/nonexistent").join(format!("{name}.aep"));
        let doc = bae_interop_ae::read_project_bytes(&file, &theirs).unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, &file, &mut stage, &|_| None).unwrap();
        let mut doc = export::export(&stage, &Default::default());
        turn_off(&mut doc.prims);
        let defs = aep::effect_definitions(&theirs).unwrap();
        // Mesh Warp's data has no place in a new file.
        let Ok(written) = aep::encode(&doc, &|m: &str| defs.get(m).cloned()) else {
            continue;
        };
        let mut old = written.clone();
        for (vector, at) in layers(&written) {
            assert_eq!(written[at] & 0x80 != 0, vector, "{name}");
            old[at] &= 0x7f;
            vectors += usize::from(vector);
            others += usize::from(!vector);
        }
        // As 0.2.0 wrote it.
        if old == written {
            assert!(mended(&old).is_none(), "{name}");
        } else {
            assert!(mended(&old).unwrap() == written, "{name}");
        }
    }
    assert!(vectors > 50 && others > 100, "{vectors} {others}");
}

/// The paragraphs in `old` that follow one another in the same style as one,
/// as BAE wrote them until 0.2.0; how many.
fn merge_paragraphs(old: &mut [u8]) -> usize {
    // `… /1 22 >> << … /1 6 >>` of the same style as `… /1 28 >>`, as long.
    let (start, end) = (&b"<< /0 << /0 << /0 (\xfe\xff) /5 << /0 "[..], &b" >> "[..]);
    let find = |b: &[u8], what: &[u8]| b.windows(what.len()).position(|w| w == what);
    let mut merged = 0;
    let mut at = 0;
    while let Some(found) = find(&old[at..], start) {
        let from = at + found;
        // A run: its style, then `/1` and its length.
        let run = |from: usize| {
            let close = from + find(&old[from..], b" >> >> /1 ").unwrap() + 10;
            let len = find(&old[close..], end).unwrap();
            let n: usize = std::str::from_utf8(&old[close..close + len])
                .unwrap()
                .parse()
                .unwrap();
            (close, n, close + len + end.len())
        };
        let (first, n, next) = run(from);
        at = next;
        if old[next..].starts_with(start) {
            let (second, m, after) = run(next);
            if old[from..first] == old[next..second] {
                let mut whole = [&old[from..first], (n + m).to_string().as_bytes(), end].concat();
                whole.resize(after - from, b' ');
                old[from..after].copy_from_slice(&whole);
                merged += 1;
            }
        }
    }
    merged
}

/// Until 0.2.0 paragraphs of the same style had one run of it: AE took them
/// for one and put them on one line. Saved again each has its own.
#[test]
fn paragraphs_written_as_one_are_mended() {
    use bae_interop_ae::aep::{mended, read_aep};
    let written = written_by_bae("text_settings", &fixture("text_settings"));
    let mut old = written.clone();
    let merged = merge_paragraphs(&mut old);
    assert!(merged > 60, "{merged}");
    let new = mended(&old).unwrap();
    assert!(mended(&new).is_none() && mended(&written).is_none());
    let texts = |file: &[u8]| read_aep(file, "x.aep").unwrap().prims;
    assert!(texts(&new) == texts(&written), "not as it is written now");
    // For After Effects to open.
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        for (name, file) in [("old", &old), ("mended", &new), ("written", &written)] {
            let name = format!("paragraphs_{name}.aep");
            std::fs::write(std::path::Path::new(&out).join(name), file).unwrap();
        }
    }
}

/// Shapes that do not draw and paragraphs on one line, in one file of 0.2.0:
/// saved once, it has neither.
#[test]
fn shapes_and_paragraphs_are_mended_in_one_go() {
    use bae_interop_ae::aep::mended;
    use bae_model::{AuthorId, Value};
    let theirs = fixture("t41");
    let file = Path::new("/nonexistent/t41.aep");
    let doc = bae_interop_ae::read_project_bytes(file, &theirs).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_document_into(&doc, file, &mut stage, &|_| None).unwrap();
    let mut lines = 0;
    for path in stage.traverse() {
        let source = stage
            .prim(&path)
            .and_then(|p| p.value("text:source").cloned());
        let Some(Value::TextDocument(mut text)) = source else {
            continue;
        };
        text.set_text("one\ntwo\nthree");
        let author = AuthorId::system();
        let set = |tx: &mut bae_model::Transaction<'_>| {
            tx.apply(bae_model::Op::SetValue {
                path: path.clone(),
                attr: "text:source".into(),
                value: Some(Value::TextDocument(text)),
            })
        };
        stage.transact(&author, "Lines", set).unwrap();
        lines += 1;
    }
    let doc = export::export(&stage, &Default::default());
    let defs = aep::effect_definitions(&theirs).unwrap();
    let written = aep::encode(&doc, &|m: &str| defs.get(m).cloned()).unwrap();
    let mut old = written.clone();
    assert!(merge_paragraphs(&mut old) >= lines && lines > 0, "{lines}");
    let (mut out, mut shapes) = (vec![], 0);
    switches(&old, &top(&old), &mut out);
    for (vector, at) in out {
        if vector {
            old[at] &= 0x7f;
            shapes += usize::from(old[at + 131 - 39] == 4);
        }
    }
    assert!(shapes > 0);
    let new = mended(&old).unwrap();
    assert!(mended(&new).is_none());
    // Both as written now: the switches, and a run for each paragraph.
    let (mut now, mut then) = (vec![], vec![]);
    switches(&new, &top(&new), &mut now);
    switches(&written, &top(&written), &mut then);
    let on = |file: &[u8], all: &[(bool, usize)]| -> Vec<bool> {
        all.iter().map(|(_, at)| file[*at] & 0x80 != 0).collect()
    };
    assert_eq!(on(&new, &now), on(&written, &then));
    assert_eq!(
        merge_paragraphs(&mut new.clone()),
        merge_paragraphs(&mut written.clone())
    );
}

/// Where the first number of each text layer's texts is in `file`.
fn text_numbers(file: &[u8]) -> Vec<usize> {
    const START: &[u8] = b"btgupgui\0\0\0\x10";
    let lists = file.windows(START.len()).enumerate();
    let lists = lists.filter(|(_, w)| *w == START);
    lists.map(|(at, _)| at + START.len()).collect()
}

/// The texts of 0.2.0 get numbers that are of what is in them, when saved again:
/// AE shows the picture it has of a number, whatever the file says now.
#[test]
fn texts_known_by_their_place_get_new_numbers() {
    use bae_interop_ae::aep::mended;
    let written = written_by_bae("t6", &fixture("t6"));
    assert!(mended(&written).is_none());
    let at = text_numbers(&written);
    assert!(at.len() > 5);
    let mut old = written.clone();
    for &at in &at {
        assert!(written[at..at + 8] != [0; 8]);
        old[at..at + 8].fill(0);
    }
    let new = mended(&old).unwrap();
    assert_eq!(text_numbers(&new), at);
    for &at in &at {
        assert!(new[at..at + 8] != [0; 8]);
        assert_eq!(new[at + 8..at + 16], written[at + 8..at + 16]);
    }
    assert!(mended(&new).is_none());
}

/// A text changed in BAE gets another number in the file After Effects saved,
/// also where that is one of 0.2.0; the other texts keep theirs.
#[test]
fn a_changed_text_has_a_new_number_and_only_that() {
    fn first_text(trees: &mut [bae_model::PrimTree]) -> Option<&mut bae_model::TextDocument> {
        trees.iter_mut().find_map(|t| {
            let found = t.spec.attrs.values_mut().find_map(|a| match &mut a.value {
                Some(bae_model::Value::TextDocument(doc)) => Some(&mut **doc),
                _ => None,
            });
            found.or_else(|| first_text(&mut t.children))
        })
    }
    for (name, copies) in [("t6", 1), ("essential_groups", 2)] {
        let ae = fixture(name);
        let file = Path::new("/nonexistent").join(name).with_extension("aep");
        let doc = bae_interop_ae::read_project_bytes(&file, &ae).unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, &file, &mut stage, &|_| None).unwrap();
        let before = export::export(&stage, &Default::default());
        let mut after = before.clone();
        first_text(&mut after.prims).unwrap().set_text("Another");
        let defs = aep::effect_definitions(&ae).unwrap();
        let lookup = |m: &str| defs.get(m).cloned();
        let edited = aep::encode_edits(&ae, &before, &after, &lookup).unwrap();
        let numbers = |file: &[u8]| -> Vec<[u8; 16]> {
            let at = text_numbers(file).into_iter();
            at.map(|at| file[at..at + 16].try_into().unwrap()).collect()
        };
        let (old, new) = (numbers(&ae), numbers(&edited));
        assert_eq!(old.len(), new.len(), "{name}");
        let changed: Vec<_> = (old.iter().zip(&new).filter(|(o, n)| o != n))
            .map(|(_, number)| &number[..8])
            .collect();
        // In `essential_groups` a layer shows the comp whose text it is, with
        // the text as it is there; another has its own.
        assert_eq!(changed.len(), copies, "{name}: {changed:?}");
        assert!(changed.iter().all(|n| *n != [0; 8] && *n == changed[0]));
        assert!(old.len() > copies, "{name}");
    }
}

/// A list's inside, by its kind and what it was.
type Change<'a> = dyn FnMut(&[u8], Vec<u8>) -> Vec<u8> + 'a;

/// `chunks` with the footage (not the solids) as `change` has it: a list's kind and
/// inside, for the lists of a source and the source itself. The lengths around it fit.
fn with_footage(chunks: &[u8], file: bool, change: &mut Change<'_>) -> Vec<u8> {
    let (mut out, mut at) = (vec![], 0);
    while at < chunks.len() {
        let len = u32::from_be_bytes(chunks[at + 4..at + 8].try_into().unwrap()) as usize;
        let end = (at + 8 + len).next_multiple_of(2).min(chunks.len());
        let (head, data) = (&chunks[at..at + 8], &chunks[at + 8..at + 8 + len]);
        let kind = data
            .get(..4)
            .filter(|k| &head[..4] == b"LIST" && k != b"btdk");
        if let Some(kind) = kind {
            let file = file || kind == b"Pin " && !data.windows(4).any(|w| w == b"Soli");
            let mut inside = with_footage(&data[4..], file, change);
            if file {
                inside = change(kind, inside);
            }
            out.extend(b"LIST");
            out.extend((inside.len() as u32 + 4).to_be_bytes());
            out.extend(kind);
            out.extend(inside);
        } else {
            out.extend(&chunks[at..end]);
        }
        at = end;
    }
    out
}

/// BAE gave each footage item a solid's colors until 0.2.1, Preserve RGB among them:
/// saved again it has what it is written with now, also when AE saved it in between.
/// What was chosen in AE stays.
#[test]
fn footage_with_the_colors_of_a_solid_is_mended() {
    use bae_interop_ae::aep::mended;
    let leaf = |id: &[u8; 4], data: &[u8]| {
        let mut out = [&id[..], &(data.len() as u32).to_be_bytes(), data].concat();
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    let at = |b: &[u8], id: &[u8; 4], len: u8| {
        let head = [&id[..], &[0, 0, 0, len]].concat();
        b.windows(8).position(|w| w == head).unwrap() + 8
    };
    let changed = |file: &[u8], change: &mut Change<'_>| {
        let len = u32::from_be_bytes(file[4..8].try_into().unwrap()) as usize + 8;
        let inside = with_footage(&file[12..len], false, change);
        let size = (inside.len() as u32 + 4).to_be_bytes();
        [&file[..4], &size, &file[8..12], &inside, &file[len..]].concat()
    };
    // The numbers BAE gave its sources then, or those the file has.
    let numbered = |mut inside: Vec<u8>, old: bool| {
        let at = at(&inside, b"pgui", 16);
        if old {
            inside[at..at + 12].fill(0);
        }
        inside
    };
    for (name, footage) in [("t23", 18), ("formats", 71)] {
        let ae = fixture(name);
        let written = written_by_bae(name, &ae);
        assert!(mended(&written).is_none(), "{name}");
        let mut count = 0;
        // As BAE wrote it.
        let mut solids = |file: &[u8], old: bool| {
            changed(file, &mut |kind, inside| match kind {
                b"Pin " => numbered(inside, old),
                b"CLRS" => {
                    count += 1;
                    let linear = inside[at(&inside, b"linl", 4)];
                    let ones = [b"embp", b"ipws", b"dcui", b"prgb", b"Mcsp"];
                    [
                        leaf(b"epid", &[255; 16]),
                        leaf(b"apid", &[255; 16]),
                        leaf(b"linl", &[linear, 0, 0, 0]),
                        ones.map(|id| leaf(id, &[1])).concat(),
                        leaf(b"Utf8", b""),
                        leaf(b"ocsp", &[1]),
                        leaf(b"Utf8", b""),
                        leaf(b"hdrm", &[1]),
                        leaf(b"Utf8", b"{}"),
                    ]
                    .concat()
                }
                _ => inside,
            })
        };
        let new = |file: &[u8]| {
            changed(file, &mut |kind, inside| match kind {
                b"Pin " => numbered(inside, true),
                _ => inside,
            })
        };
        let before = solids(&written, true);
        assert!(mended(&before).unwrap() == new(&written), "{name}");
        // The same from After Effects, or from BAE since, is someone's choice.
        assert!(mended(&solids(&ae, false)).is_none(), "{name}");
        assert!(mended(&solids(&written, false)).is_none(), "{name}");
        assert_eq!(count, 3 * footage, "{name}");
        // Saved by After Effects in between: its own of the file stay.
        let marked = |file: &[u8]| {
            changed(file, &mut |kind, mut inside| match kind {
                b"Pin " => numbered(inside, true),
                b"CLRS" if inside[at(&inside, b"ipws", 1)] == 0 => {
                    let after = at(&inside, b"ipws", 1) + 2;
                    inside.splice(after..after, leaf(b"prgb", &[1]));
                    inside
                }
                _ => inside,
            })
        };
        assert!(mended(&marked(&ae)).unwrap() == new(&ae), "{name}");
    }
}

/// The script and the kind of outlines of BAE's fonts are put into its texts,
/// where After Effects needs them to find a font; its own records stay.
#[test]
fn fonts_have_their_records_in_bae_texts_only() {
    use bae_interop_ae::aep::{FontRecord, with_font_records};
    let theirs = fixture("t6");
    let of = |kind| FontRecord { kind, axes: vec![] };
    let chinese = |name: &str| (name != "Helvetica").then(|| of([3, 2]));
    assert!(with_font_records(&theirs, &mut |_| Some(of([3, 2]))).is_none());
    let plain = written_by_bae("t6", &theirs);
    assert!(with_font_records(&plain, &mut |_| None).is_none());
    assert!(with_font_records(&plain, &mut |_| Some(of([0, 1]))).is_none());
    let found = with_font_records(&plain, &mut |name| chinese(name)).unwrap();
    let count = |file: &[u8], what: &[u8]| file.windows(what.len()).filter(|w| *w == what).count();
    let (bare, full) = (b") /2 1 >> >> >>", b") /1 3 /2 2 >> >> >>");
    assert!(count(&found, full) > 0 && count(&found, bare) < count(&plain, bare));
    // Only that: read again it is the same project.
    let read = |bytes: &[u8]| {
        let file = Path::new("/nonexistent/t6.aep");
        bae_interop_ae::read_project_bytes(file, bytes).unwrap()
    };
    assert!(read(&found).prims == read(&plain).prims);
    // An instance of a variable font: where it is on the font's axes.
    let axes = vec![3.0, 0.699_996_95];
    let black = FontRecord { kind: [0, 1], axes };
    let placed = with_font_records(&plain, &mut |_| Some(black.clone())).unwrap();
    assert!(count(&placed, b") /2 1 /4 [ 196608 45875 ] >> >> >>") > 0);
    assert!(read(&placed).prims == read(&plain).prims);
}

/// A comp made between two saves was written without the view records AE needs
/// after each comp and footage item. Saved again it has them.
#[test]
fn items_without_their_views_are_mended() {
    use bae_interop_ae::aep::mended;
    /// `raw` without what follows each item, and how many had something.
    fn without_views(raw: &[u8], items: &mut usize) -> Vec<u8> {
        let (mut at, mut out, mut after) = (0, vec![], false);
        while at + 8 <= raw.len() {
            let len = u32::from_be_bytes(raw[at + 4..at + 8].try_into().unwrap()) as usize;
            let data = &raw[at + 8..at + 8 + len];
            let end = at + 8 + len.next_multiple_of(2);
            let kind = raw[at..].starts_with(b"LIST").then(|| &data[..4]);
            let views = raw[at] == b'f' || kind == Some(b"FEE ") || kind == Some(b"Ewst");
            if after && views {
                *items += usize::from(raw[at..].starts_with(b"fvdv"));
            } else if matches!(kind, Some(b"Fold" | b"Sfdr" | b"Item")) {
                let inside = without_views(&data[4..], items);
                out.extend(b"LIST");
                out.extend((inside.len() as u32 + 4).to_be_bytes());
                out.extend(&data[..4]);
                out.extend(inside);
                after = kind == Some(b"Item");
            } else {
                out.extend(&raw[at..end]);
                after = false;
            }
            at = end;
        }
        out
    }
    // Comps, footage and folders.
    let mut all = 0;
    for name in ["t1", "t23", "formats", "essential_groups"] {
        let written = written_by_bae(name, &fixture(name));
        let len = u32::from_be_bytes(written[4..8].try_into().unwrap()) as usize;
        let mut items = 0;
        let body = without_views(&written[12..8 + len], &mut items);
        let size = (body.len() as u32 + 4).to_be_bytes();
        let old = [&b"RIFX"[..], &size, b"Egg!", &body, &written[8 + len..]].concat();
        assert!(old.len() < written.len(), "{name}");
        assert!(mended(&old).unwrap() == written, "{name}");
        all += items;
    }
    assert!(all > 20, "{all}");
}

/// BAE's files of before 0.2 have an Invert (and five more of AE's effects)
/// without the data AE needs. Saved again they have it, where AE has it.
#[test]
fn effects_without_their_data_are_mended() {
    /// `raw` with this data in each Invert's `sdat` (`None`: without it), and
    /// none in the effect's definition (`EfDf`), as BAE writes it.
    fn with(raw: &[u8], data: Option<&[u8]>, within: [bool; 2], out: &mut Vec<u8>) {
        let (mut at, mut name) = (0, &[][..]);
        while at + 8 <= raw.len() {
            let len = u32::from_be_bytes(raw[at + 4..at + 8].try_into().unwrap()) as usize;
            let (id, inside) = (&raw[at..at + 4], &raw[at + 8..at + 8 + len]);
            let end = at + 8 + len.next_multiple_of(2);
            let mut chunk = |inside: &[u8]| {
                out.extend([id, &(inside.len() as u32).to_be_bytes(), inside].concat());
                out.resize(out.len().next_multiple_of(2), 0);
            };
            let [definition, invert] = within;
            if id == b"tdmn" {
                name = inside;
            }
            if id == b"LIST" && !inside.starts_with(b"btdk") {
                let mut list = inside[..4].to_vec();
                let within = match &inside[..4] {
                    b"EfDf" => [true, false],
                    b"sspc" => [definition, name.starts_with(b"ADBE Invert\0")],
                    _ => within,
                };
                with(&inside[4..], data, within, &mut list);
                chunk(&list);
            } else if id != b"sdat" || !invert {
                out.extend_from_slice(&raw[at..end]);
            } else if let (Some(data), false) = (data, definition) {
                chunk(data);
            }
            at = end;
        }
    }
    let theirs = fixture("t4");
    let of = |data: Option<&[u8]>| {
        let end = 8 + u32::from_be_bytes(theirs[4..8].try_into().unwrap()) as usize;
        let mut out = theirs[..12].to_vec();
        with(&theirs[12..end], data, [false; 2], &mut out);
        let len = out.len() as u32 - 8;
        out[4..8].copy_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&theirs[end..]);
        out
    };
    let old = of(None);
    let whole = of(Some(&[0; 9248]));
    assert_eq!(whole.len() - old.len(), 8 + 9248);
    assert!(bae_interop_ae::aep::mended(&old).unwrap() == whole);
    assert_eq!(bae_interop_ae::aep::mended(&whole), None);
}

/// puppet and puppet_layers: a Puppet effect's settings and pins.
#[test]
fn puppet_pins_are_laid_out_as_ae() {
    for (name, pins) in [("puppet", 12), ("puppet_layers", 9), ("puppet_legacy", 3)] {
        let (_, ours) = compare(name);
        let places = |p: &&String| p.ends_with("/ADBE FreePin3 PosPin Position#1");
        assert_eq!(ours.keys().filter(places).count(), pins, "{name}");
    }
}

/// Every named layer's `ldta` (its header) by layer name.
fn layer_headers<'a>(nodes: &[Node<'a>], out: &mut HashMap<String, &'a [u8]>) {
    for n in nodes {
        if n.kind == Some(*b"Layr")
            && let (Some(ld), Some(name)) = (child(n, b"ldta"), child(n, b"Utf8"))
        {
            out.insert(utf8(name.data), ld.data);
        }
        layer_headers(&n.children, out);
    }
}

/// t22 (build_t22.jsx): one-node and two-node cameras with zoom keyed and
/// depth of field set, the four kinds of light with their options, a 3D
/// solid, and comps with each 3D renderer. Besides the streams, a camera's
/// or light's header says what it is: its kind and light type, its
/// switches (always 3D; towards its point of interest or along its path),
/// no source, and AE's camera constant.
#[test]
fn cameras_and_lights_are_laid_out_as_ae() {
    // Cameras and lights of earlier projects too.
    for name in ["t1", "t3", "t9", "t17"] {
        compare(name);
    }
    let (compared, ours) = compare("t22");
    assert!(compared >= 60, "{compared} streams compared");
    for mn in [
        "ADBE Camera Options Group#1/ADBE Camera Zoom#1",
        "ADBE Camera Options Group#1/ADBE Iris Hightlight Saturation#1",
        "ADBE Light Options Group#1/ADBE Light Cone Angle#1",
        "ADBE Light Options Group#1/ADBE Light Shadow Diffusion#1",
    ] {
        assert!(ours.keys().any(|p| p.ends_with(mn)), "{mn} not written");
    }
    let ae_bytes = fixture("t22");
    let bae_bytes = written_by_bae("t22", &ae_bytes);
    let (ae, bae) = (top(&ae_bytes), top(&bae_bytes));
    let (mut theirs, mut ours) = (HashMap::new(), HashMap::new());
    layer_headers(&ae, &mut theirs);
    layer_headers(&bae, &mut ours);
    let fields = [5, 38, 39, 40, 41, 42, 43, 59, 61, 99, 107, 131, 139, 151]
        .into_iter()
        .chain(152..160);
    for name in [
        "One", "Two", "Par", "Spot", "Point", "Amb", "AdvCam", "C4dCam",
    ] {
        let (t, o) = (theirs[name], ours[name]);
        let differ: Vec<_> = fields
            .clone()
            .filter(|&i| t[i] != o[i])
            .map(|i| format!("byte {i}: AE {:#04x}, BAE {:#04x}", t[i], o[i]))
            .collect();
        assert!(differ.is_empty(), "{name}: {differ:?}");
    }
    // Each comp's renderer.
    let renderers = |nodes: &[Node<'_>]| -> Vec<String> {
        fn walk(nodes: &[Node<'_>], out: &mut Vec<String>) {
            for n in nodes {
                if n.kind == Some(*b"PRin") {
                    let prin = child(n, b"prin").unwrap().data;
                    let prda = child(n, b"prda").unwrap().data;
                    out.push(format!("{} {:?}", utf8(&prin[4..52]), prda));
                }
                walk(&n.children, out);
            }
        }
        let mut out = vec![];
        walk(nodes, &mut out);
        out.sort();
        out
    };
    assert_eq!(renderers(&bae), renderers(&ae));
}

/// A footage item's fields that say how AE reads its file, by the file
/// (a placeholder: by its name).
fn footage_items(nodes: &[Node<'_>], out: &mut BTreeMap<String, Vec<String>>) {
    for n in nodes {
        if n.kind == Some(*b"Pin ") {
            let sspc = child(n, b"sspc").unwrap().data;
            let opti = child(n, b"opti").unwrap().data;
            let alias = list(n, b"Als2")
                .and_then(|a| child(a, b"alas"))
                .map(|a| serde_json::from_slice::<serde_json::Value>(a.data).unwrap());
            // The prefix and suffix of a sequence's frames.
            let names: Vec<String> = n
                .children
                .iter()
                .skip_while(|c| c.kind != Some(*b"Als2"))
                .skip(1)
                .take_while(|c| &c.id == b"Utf8" && c.kind.is_none())
                .map(|c| utf8(c.data))
                .collect();
            let key = alias.as_ref().map_or_else(
                || utf8(&opti[10..58]),
                |a| a["fullpath"].as_str().unwrap().to_owned(),
            );
            let byte = |i: usize| format!("{i}:{:02x}", sspc[i]);
            let mut fields = vec![
                format!("importer {:?}", String::from_utf8_lossy(&sspc[22..26])),
                format!("options {:?}", opti.get(..10)),
                format!(
                    "folder {:?}",
                    alias.as_ref().map(|a| a["target_is_folder"].clone())
                ),
                format!("names {names:?}"),
            ];
            // The generic record's container and creator (its format is
            // the file's codec, which AE reads from the file).
            if opti.len() == 58 {
                fields.push(format!("generic {:?} {}", &opti[30..38], opti[42]));
            }
            // Size, length, rates; flags; audio; the sequence's numbering.
            fields.extend(
                (30..62)
                    .chain([64, 65, 69, 73, 79, 97, 99, 100, 101, 112, 114, 115])
                    .chain(152..156)
                    .chain([159])
                    .chain(168..188)
                    .chain([199, 201])
                    .map(byte),
            );
            // Preserve RGB and the other of a solid's own, whether its colors are the
            // project's, and whether AE is told the file's space.
            let colors = list(n, b"CLRS").unwrap();
            let has = |id: &[u8; 4]| child(colors, id).map(|c| c.data);
            fields.push(format!("colors {:?} {:?}", has(b"prgb"), has(b"dcui")));
            fields.push(format!("project's colors {:?}", has(b"ipws")));
            let assigned = colors.children.iter().skip_while(|c| &c.id != b"ocsp");
            let assigned = assigned.skip(1).map(|c| c.data).next().unwrap();
            fields.push(format!("space {}", !assigned.is_empty()));
            out.insert(key, fields);
        }
        footage_items(&n.children, out);
    }
}

/// t23 (build_t23.jsx): PNG, TIFF and EXR sequences (one missing frame,
/// two with their rate conformed, one to 29.97), stills in each image
/// format, a QuickTime and an MP4 movie, WAV, AIFF and AAC audio, a
/// placeholder and a file that is gone. Not compared: what AE takes from
/// the file again when it opens the project (its bit depth, a movie's
/// codec, a PNG's color type, a TIFF's or PSD's channels).
///
/// `sspc` byte 115 says whether the file was there when the project was
/// saved. AE set it where it made t23 (`build_t23_media.py`'s files there,
/// `gone.png` not); BAE sets it as the machine that writes finds the file,
/// so it is expected as found on the machine running the test. AE 26.2.1
/// looks every file up again when it opens a project and does not go by
/// it (a file there marked gone opens, a gone one marked there is missing).
#[test]
fn footage_is_laid_out_as_ae() {
    footage_as_ae("t23", 18);
}

/// formats (build_formats.jsx): a file in each format AE imports, 71 in all.
#[test]
fn every_format_ae_imports_is_laid_out_as_ae() {
    footage_as_ae("formats", 71);
}

fn footage_as_ae(name: &str, count: usize) {
    compare(name);
    let ae_bytes = fixture(name);
    let bae_bytes = written_by_bae(name, &ae_bytes);
    let (mut theirs, mut ours) = (BTreeMap::new(), BTreeMap::new());
    footage_items(&top(&ae_bytes), &mut theirs);
    footage_items(&top(&bae_bytes), &mut ours);
    assert_eq!(theirs.len(), count, "{:?}", theirs.keys());
    for (file, fields) in &mut theirs {
        // Files and sequence folders (the placeholder has no path).
        if file.starts_with('/') {
            let gone = !std::path::Path::new(file).exists();
            for f in fields.iter_mut().filter(|f| f.starts_with("115:")) {
                *f = format!("115:{:02x}", u8::from(gone));
            }
        }
    }
    let mut errors = vec![];
    for (file, fields) in &theirs {
        let Some(o) = ours.get(file) else {
            errors.push(format!("{file}: not written"));
            continue;
        };
        for (a, b) in fields.iter().zip(o) {
            // How an EXR's alpha is taken goes by whether it has one.
            let alpha = file.ends_with("xr") && ["69:", "73:"].iter().any(|at| a.starts_with(at));
            // The space of a movie AE looks for again when it opens the project,
            // sound has no colors, and an EPS is written as a PDF.
            let kind = Path::new(file).file_stem().unwrap() == "still";
            let space = a.starts_with("space") && (!kind || file.ends_with(".eps"));
            if a != b && !alpha && !space {
                errors.push(format!("{file}: AE {a}, BAE {b}"));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// Time remapping (t9).
#[test]
fn time_remapping_is_laid_out_as_ae() {
    compare("t9");
}

/// A reversed layer's keys and Dancing Dissolve (t2), RotoBezier masks
/// (t5).
#[test]
fn reversed_layers_dissolves_and_roto_masks_are_laid_out_as_ae() {
    for name in ["t2", "t5"] {
        compare(name);
    }
}

/// Gradient colors and vector footage (t10, t16).
#[test]
fn gradients_and_vector_footage_are_laid_out_as_ae() {
    for name in ["t10", "t16"] {
        compare(name);
    }
}

/// Effects with custom data (hue_saturation), layer and mask parameters
/// (audio_spectrum), AE's own effects of every category, with each kind of
/// parameter (t24).
#[test]
fn effect_parameters_are_laid_out_as_ae() {
    for name in ["hue_saturation", "audio_spectrum", "t24", "t26"] {
        compare(name);
    }
}

/// Composition Settings as AE writes them (t25): the resolution (`cdta`
/// 0–3), the start timecode (164–171, read as seconds) and drop-frame
/// timecode (`cdrp`), comp by comp.
#[test]
fn comp_settings_are_laid_out_as_ae() {
    fn settings(nodes: &[Node<'_>], out: &mut BTreeMap<String, ([u8; 4], f64, Vec<u8>)>) {
        for n in nodes {
            if n.kind == Some(*b"Item")
                && let (Some(cdta), Some(cdrp), Some(name)) =
                    (child(n, b"cdta"), child(n, b"cdrp"), child(n, b"Utf8"))
            {
                let d = cdta.data;
                let word =
                    |at: usize| f64::from(u32::from_be_bytes(d[at..at + 4].try_into().unwrap()));
                out.insert(
                    utf8(name.data),
                    (
                        d[..4].try_into().unwrap(),
                        word(164) / word(168),
                        cdrp.data.to_vec(),
                    ),
                );
            }
            settings(&n.children, out);
        }
    }
    let ae_bytes = fixture("t25");
    let bae_bytes = written_by_bae("t25", &ae_bytes);
    let (mut theirs, mut ours) = (BTreeMap::new(), BTreeMap::new());
    settings(&top(&ae_bytes), &mut theirs);
    settings(&top(&bae_bytes), &mut ours);
    assert_eq!(theirs.len(), 9);
    for (comp, (resolution, start, drop_frame)) in &theirs {
        let o = &ours[comp];
        assert_eq!((&o.0, &o.2), (resolution, drop_frame), "{comp}");
        assert!((o.1 - start).abs() < 1e-9, "{comp}: {} {start}", o.1);
    }
}

/// Each effect lists AE's parameters, in AE's order and with AE's kinds
/// (popups with as many items): t24's 33 effects from every category of
/// the Effect menu, Hue/Saturation and Audio Spectrum.
#[test]
fn effect_parameters_are_listed_as_in_ae() {
    for name in ["t24", "hue_saturation", "audio_spectrum"] {
        let ae_bytes = fixture(name);
        let bae_bytes = written_by_bae(name, &ae_bytes);
        let (mut theirs, mut ours) = (BTreeMap::new(), BTreeMap::new());
        param_lists(&top(&ae_bytes), &mut theirs);
        param_lists(&top(&bae_bytes), &mut ours);
        assert!(!ours.is_empty(), "{name}");
        for (effect, params) in &ours {
            assert_eq!(Some(params), theirs.get(effect), "{name}: {effect}");
        }
    }
}

/// Every footage item, comp and layer (the comps' hidden views and marker
/// layer too) has a guide list (`Gide`), empty, as AE writes it: without
/// them AE opens the project but does not save it.
#[test]
fn every_item_and_layer_has_a_guide_list_as_in_ae() {
    fn guide_lists<'a>(nodes: &[Node<'a>], out: &mut Vec<(String, Option<Vec<u8>>)>) {
        for n in nodes {
            let kind = n.kind.unwrap_or_default();
            let item = &kind == b"Item" && child(n, b"sfdt").is_none();
            let layer = matches!(&kind, b"Layr" | b"DLay" | b"SLay" | b"CLay" | b"SecL");
            if item || layer {
                let guides = list(n, b"Gide").map(|g| {
                    let mut bytes = child(g, b"gdta").unwrap().data.to_vec();
                    bytes.extend(child(list(g, b"list").unwrap(), b"lhd3").unwrap().data);
                    bytes
                });
                out.push((String::from_utf8_lossy(&kind).into_owned(), guides));
            }
            guide_lists(&n.children, out);
        }
    }
    for name in ["t25", "t22", "t23", "t24"] {
        let ae_bytes = fixture(name);
        let bae_bytes = written_by_bae(name, &ae_bytes);
        let (mut theirs, mut ours) = (vec![], vec![]);
        guide_lists(&top(&ae_bytes), &mut theirs);
        guide_lists(&top(&bae_bytes), &mut ours);
        let empty = theirs[0].1.clone().expect("AE writes guide lists");
        assert!(
            theirs.iter().all(|(_, g)| g.as_ref() == Some(&empty)),
            "{name}"
        );
        assert!(!ours.is_empty());
        for (kind, guides) in &ours {
            assert_eq!(guides.as_ref(), Some(&empty), "{name}: {kind}");
        }
    }
}

/// The comps' hidden layers (the default camera, the six side views 5000
/// pixels out, the three custom views a default zoom out, the marker
/// layer) carry the Transform values AE gives them, whatever the comp's
/// size and pixel aspect (t17's six comps, t22, t25).
#[test]
fn hidden_layers_are_placed_as_in_ae() {
    fn values(nodes: &[Node<'_>], out: &mut Vec<Vec<(String, Vec<u8>)>>) {
        for n in nodes {
            if matches!(
                &n.kind.unwrap_or_default(),
                b"DLay" | b"SLay" | b"CLay" | b"SecL"
            ) {
                let root = list(n, b"tdgp").expect("a property group");
                let mut name = String::new();
                let mut transform = None;
                for c in &root.children {
                    if &c.id == b"tdmn" {
                        name = utf8(c.data);
                    } else if c.kind == Some(*b"tdgp") && name == "ADBE Transform Group" {
                        transform = Some(c);
                    }
                }
                let mut props = vec![];
                let mut mn = String::new();
                for c in &transform.expect("a Transform group").children {
                    if &c.id == b"tdmn" {
                        mn = utf8(c.data);
                    } else if c.kind == Some(*b"tdbs") {
                        props.push((mn.clone(), child(c, b"cdat").unwrap().data.to_vec()));
                    } else if c.kind == Some(*b"otst") {
                        let t = list(c, b"tdbs").unwrap();
                        props.push((mn.clone(), child(t, b"cdat").unwrap().data.to_vec()));
                    }
                }
                out.push(props);
                continue;
            }
            values(&n.children, out);
        }
    }
    for name in ["t17", "t22", "t25"] {
        let ae_bytes = fixture(name);
        let bae_bytes = written_by_bae(name, &ae_bytes);
        let (mut theirs, mut ours) = (vec![], vec![]);
        values(&top(&ae_bytes), &mut theirs);
        values(&top(&bae_bytes), &mut ours);
        assert_eq!(theirs.len(), ours.len(), "{name}");
        assert_eq!(theirs.len() % 11, 0, "{name}");
        // Doubles within 1e-6 (AE keeps the default zoom as 1777.77777773).
        let doubles = |d: &[u8]| -> Vec<f64> {
            d.as_chunks::<8>()
                .0
                .iter()
                .map(|b| f64::from_be_bytes(*b))
                .collect()
        };
        for (i, (t, o)) in theirs.iter().zip(&ours).enumerate() {
            let same = t.len() == o.len()
                && t.iter().zip(o).all(|((mt, dt), (mo, dout))| {
                    let (vt, vo) = (doubles(dt), doubles(dout));
                    mt == mo
                        && vt.len() == vo.len()
                        && vt
                            .iter()
                            .zip(&vo)
                            .all(|(a, b)| (a - b).abs() <= 1e-6 * a.abs().max(1.))
                });
            let show = |p: &[(String, Vec<u8>)]| -> Vec<String> {
                p.iter()
                    .map(|(mn, d)| format!("{mn} {:?}", &doubles(d)[..3.min(d.len() / 8)]))
                    .collect()
            };
            assert!(
                same,
                "{name}: hidden layer {i}\n{:#?}\n{:#?}",
                show(t),
                show(o)
            );
        }
    }
}

/// Levels', Curves' and Hue/Saturation's data as AE writes it, byte for
/// byte: each instance's (one block per key when keyed, the keys counting
/// down from 1 to 0 in the value's place) and Levels' and Curves' defaults
/// in the effects' parameter lists. t11 and t26 (Curves from AE's presets,
/// Levels with each channel set; Levels, Curves and Hue/Saturation keyed),
/// levels_channels, hue_saturation.
#[test]
fn effect_data_is_laid_out_as_ae() {
    for name in ["t11", "t26", "levels_channels", "hue_saturation"] {
        let ae_bytes = fixture(name);
        let bae_bytes = written_by_bae(name, &ae_bytes);
        let ((theirs, ae_defaults), (ours, bae_defaults)) =
            (effect_data(&ae_bytes), effect_data(&bae_bytes));
        assert!(!theirs.is_empty(), "{name}");
        assert_same_effect_data(name, &theirs, &ours);
        for (mn, d) in &bae_defaults {
            assert_eq!(Some(d), ae_defaults.get(mn), "{name}: default of {mn}");
        }
    }
}

/// Levels', Curves' and Hue/Saturation's data in what After Effects saved
/// of BAE's `.aep`
/// (`tools/ae/aep_check --save-copy`, the folder in `BAE_AE_SAVED_COPIES`;
/// see `what_ae_saves_of_new_aep_files_reads_back_the_same` in import.rs)
/// is AE's own, byte for byte (the 256 levels of each curve included): of
/// t11, t26, levels_channels and hue_saturation, the data in the fixture. Without the
/// variable it checks nothing (the copies are AE's files, kept out of the
/// repository).
#[test]
fn what_ae_saves_of_effect_data_is_aes_own_data() {
    let Some(dir) = std::env::var_os("BAE_AE_SAVED_COPIES") else {
        return;
    };
    let mut checked = 0;
    for name in ["t11", "t26", "levels_channels", "hue_saturation"] {
        let Ok(copy) = std::fs::read(Path::new(&dir).join(format!("{name}_bae.aep"))) else {
            continue;
        };
        let (theirs, ours) = (effect_data(&fixture(name)).0, effect_data(&copy).0);
        assert_same_effect_data(name, &theirs, &ours);
        checked += 1;
    }
    assert!(
        checked > 0,
        "no t11, t26, levels_channels or hue_saturation in {dir:?}"
    );
}

/// Each Levels', Curves' and Hue/Saturation's data parameter of a project,
/// in order: its
/// match name, its data (`aRbp`, one per key when keyed) and its keys' value
/// slots; and the data each one's parameter list holds (by match name).
type CustomBlocks = Vec<(String, Vec<Vec<u8>>, Vec<f64>)>;
fn effect_data(bytes: &[u8]) -> (CustomBlocks, BTreeMap<String, Vec<u8>>) {
    fn data(nodes: &[Node<'_>], out: &mut CustomBlocks, defaults: &mut BTreeMap<String, Vec<u8>>) {
        let ours = |mn: &str| {
            [
                "ADBE Easy Levels2-",
                "ADBE CurvesCustom-",
                "ADBE HUE SATURATION-",
            ]
            .iter()
            .any(|e| mn.starts_with(e))
        };
        let mut mn = String::new();
        let mut keys = vec![];
        for n in nodes {
            // AE's project-wide effect definitions repeat an instance.
            if n.kind == Some(*b"EfdG") {
                continue;
            }
            if &n.id == b"tdmn" {
                mn = utf8(n.data);
            } else if &n.id == b"aRbp" && n.kind.is_none() && ours(&mn) {
                // In a parameter list (`parT`): the default.
                defaults
                    .entry(mn.clone())
                    .or_insert_with(|| n.data.to_vec());
            } else if n.kind == Some(*b"tdbs") {
                keys = list(n, b"list")
                    .and_then(|l| child(l, b"ldat"))
                    .map_or(vec![], |d| {
                        d.data
                            .as_chunks::<64>()
                            .0
                            .iter()
                            .map(|r| f64::from_be_bytes(r[16..24].try_into().unwrap()))
                            .collect()
                    });
            } else if n.kind == Some(*b"aRbs") && ours(&mn) {
                let blocks = n
                    .children
                    .iter()
                    .filter(|c| &c.id == b"aRbp")
                    .map(|c| c.data.to_vec())
                    .collect();
                out.push((mn.clone(), blocks, std::mem::take(&mut keys)));
            }
            data(&n.children, out, defaults);
        }
    }
    let (mut blocks, mut defaults) = (vec![], BTreeMap::new());
    data(&top(bytes), &mut blocks, &mut defaults);
    (blocks, defaults)
}

/// `ours` holds AE's data `theirs` byte for byte, but for what is Curves'
/// editor's: the point each channel had selected (none in BAE's) and the
/// stale memory AE leaves in the point slots past each channel's count.
fn assert_same_effect_data(name: &str, theirs: &CustomBlocks, ours: &CustomBlocks) {
    let points_only = |d: &[u8]| {
        let mut d = d.to_vec();
        if d.len() == 1644 {
            for ch in 0..5 {
                let r = 4 + 5 * 256 + 72 * ch;
                let count = u32::from_be_bytes(d[r + 64..r + 68].try_into().unwrap());
                d[r + 4 * count.min(16) as usize..r + 64].fill(0);
                d[r + 68..r + 72].fill(0xff);
            }
        }
        d
    };
    assert_eq!(theirs.len(), ours.len(), "{name}");
    for ((mn, t, tk), (_, o, ok)) in theirs.iter().zip(ours) {
        assert_eq!(t.len(), o.len(), "{name}: {mn} blocks");
        for (i, (a, b)) in t.iter().zip(o).enumerate() {
            let (a, b) = (points_only(a), points_only(b));
            let at = a.iter().zip(&b).position(|(x, y)| x != y);
            assert!(a == b, "{name}: {mn} block {i} differs at {at:?}");
        }
        assert_eq!(tk, ok, "{name}: {mn} keys");
    }
}

/// Each layer's Layer Styles group (`tdgp` body), in the file's order.
fn style_groups<'a>(nodes: &[Node<'a>], out: &mut Vec<&'a [u8]>) {
    for n in nodes {
        if n.kind == Some(*b"Layr") {
            let root = list(n, b"tdgp").expect("the layer's properties");
            let at = root
                .children
                .iter()
                .position(|c| &c.id == b"tdmn" && utf8(c.data) == "ADBE Layer Styles");
            if let Some(at) = at {
                out.push(root.children[at + 1].data);
            }
        } else {
            style_groups(&n.children, out);
        }
    }
}

/// `body` (a group's) with the influence of its one-dimensional keys' eases
/// cleared: AE keeps none on a linear key, BAE reads it as 16.67% and
/// writes that back (every property's keys, not only layer styles').
fn without_eases(body: &[u8]) -> Vec<u8> {
    fn clear(nodes: &[Node<'_>], base: usize, out: &mut [u8]) {
        for n in nodes {
            if n.kind == Some(*b"list")
                && let (Some(head), Some(data)) = (child(n, b"lhd3"), child(n, b"ldat"))
                && words(head.data)[4] == 48
            {
                let at = data.data.as_ptr() as usize - base;
                for r in out[at..at + data.data.len()].chunks_mut(48) {
                    r[24..32].fill(0);
                    r[40..48].fill(0);
                }
            }
            clear(&n.children, base, out);
        }
    }
    let mut out = body.to_vec();
    clear(&parse(&body[4..]), body.as_ptr() as usize, &mut out);
    out
}

/// t27 as BAE reads it: each layer's layer styles taken over as BAE's own
/// (the `layer_styles` prim), with the styles build_t27.jsx added, whether
/// each is on and whether the whole group is.
fn t27_with_bae_styles() -> bae_interop_ae::Interchange {
    use bae_model::effect::param_attr;
    use bae_model::layer_styles::{self as styles, GROUPS};
    use bae_model::{PrimTree, Value};
    let ae = fixture("t27");
    let file = Path::new("/nonexistent/t27.aep");
    let doc = bae_interop_ae::read_project_bytes(file, &ae).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_document_into(&doc, file, &mut stage, &|_| None).unwrap();
    let doc = export::export(&stage, &Default::default());
    // Layer → its styles on, its styles off, and whether the group is on.
    let all = &[
        "dropShadow",
        "innerShadow",
        "outerGlow",
        "innerGlow",
        "bevelEmboss",
        "chromeFX",
        "solidFill",
        "gradientFill",
        "frameFX",
    ][..];
    let layers: &[(&str, &[&str], &[&str], bool)] = &[
        ("defaults", all, &[], true),
        ("drop shadow", &["dropShadow"], &[], true),
        ("stroke keyed", &["frameFX"], &[], true),
        ("drop shadow off", &["solidFill"], &["dropShadow"], true),
        ("styles off", &["dropShadow"], &[], false),
        ("blending", &["solidFill"], &[], true),
        ("gradients", &["outerGlow", "gradientFill"], &[], true),
        (
            "bevel satin glow",
            &["innerShadow", "innerGlow", "bevelEmboss", "chromeFX"],
            &[],
            true,
        ),
        ("every property", all, &[], true),
    ];
    fn each(trees: &[PrimTree], f: &mut dyn FnMut(&PrimTree)) {
        for t in trees {
            f(t);
            each(&t.children, f);
        }
    }
    let number = |t: &PrimTree, k: &str| {
        let v = t.spec.attrs.get(k)?.value.as_ref()?;
        v.as_f64().or_else(|| v.as_bool().map(f64::from))
    };
    let mut done = 0;
    each(&doc.prims, &mut |t| {
        if t.spec.prim_type.as_ref().map(|p| p.as_str()) != Some("Layer") {
            return;
        }
        let name = t.spec.attrs["name"]
            .value
            .as_ref()
            .and_then(Value::as_str)
            .unwrap();
        let &(_, on, off, enabled) = layers
            .iter()
            .find(|l| l.0 == name)
            .unwrap_or_else(|| panic!("layer {name}"));
        let s = t
            .children
            .iter()
            .find(|c| c.name == styles::PRIM)
            .unwrap_or_else(|| panic!("{name}: no styles"));
        assert_eq!(
            number(s, "enabled"),
            Some(f64::from(u8::from(enabled))),
            "{name}"
        );
        for g in &GROUPS[1..] {
            let want = if on.contains(&g.token) {
                Some(1.)
            } else if off.contains(&g.token) {
                Some(0.)
            } else {
                None
            };
            assert_eq!(
                number(s, &param_attr(g.enabled)),
                want,
                "{name}: {}",
                g.token
            );
        }
        let raw = t
            .spec
            .attrs
            .keys()
            .find(|k| k.starts_with("ae:ADBE_Layer_Styles"));
        assert!(raw.is_none(), "{name}: {raw:?} left as AE's");
        done += 1;
    });
    assert_eq!(done, layers.len());
    doc
}

/// BAE's own layer styles are written as AE writes them, byte for byte:
/// each of t27's layers (every style at its defaults; values, a key, an
/// expression; a style turned off; the whole group off; Blending Options;
/// gradients; every property of every style changed) has the Layer Styles
/// group AE wrote. And every layer without styles has the hidden group AE
/// keeps (t2).
#[test]
fn layer_styles_are_laid_out_as_ae() {
    let doc = t27_with_bae_styles();
    let ae = fixture("t27");
    let defs = aep::effect_definitions(&ae).unwrap();
    let lookup = |m: &str| defs.get(m).cloned();
    assert_eq!(aep::unwritable(&doc, &lookup), []);
    let bae = aep::encode(&doc, &lookup).unwrap();
    let (mut theirs, mut ours) = (vec![], vec![]);
    style_groups(&top(&ae), &mut theirs);
    style_groups(&top(&bae), &mut ours);
    assert_eq!(theirs.len(), 9);
    assert_eq!(theirs.len(), ours.len());
    for (i, (a, b)) in theirs.iter().zip(&ours).enumerate() {
        let (a, b) = (without_eases(a), without_eases(b));
        let at = a.iter().zip(&b).position(|(x, y)| x != y);
        assert!(
            a == b,
            "layer {}: differs at {at:?} ({} / {} bytes)",
            i + 1,
            a.len(),
            b.len()
        );
    }
    let t2 = fixture("t2");
    let (mut theirs, mut ours) = (vec![], vec![]);
    style_groups(&top(&t2), &mut theirs);
    let bae_t2 = written_by_bae("t2", &t2);
    style_groups(&top(&bae_t2), &mut ours);
    assert!(!theirs.is_empty());
    assert_eq!(theirs, ours);
}

/// The `layer_styles` prim BAE made for one of t27's layers
/// (`t27_with_bae_styles`).
fn t27_styles_of(layer: &str) -> bae_model::PrimTree {
    fn find(trees: &[bae_model::PrimTree], layer: &str) -> Option<bae_model::PrimTree> {
        trees.iter().find_map(|t| {
            let named = t
                .spec
                .attrs
                .get("name")
                .and_then(|a| a.value.as_ref())
                .and_then(bae_model::Value::as_str)
                == Some(layer);
            if named
                && t.spec
                    .prim_type
                    .as_ref()
                    .is_some_and(|p| p.as_str() == "Layer")
            {
                t.children
                    .iter()
                    .find(|c| c.name == bae_model::layer_styles::PRIM)
                    .cloned()
            } else {
                find(&t.children, layer)
            }
        })
    }
    find(&t27_with_bae_styles().prims, layer).unwrap()
}

/// Layer styles added in BAE to a layer of a project opened from AE (t2)
/// go into AE's file where AE keeps them: the layer's Layer Styles group
/// becomes the one a new file has; nothing else changes.
#[test]
fn layer_styles_added_to_a_project_opened_from_ae_are_written_into_it() {
    let ae = fixture("t2");
    let file = Path::new("/nonexistent/t2.aep");
    let doc = bae_interop_ae::read_project_bytes(file, &ae).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_document_into(&doc, file, &mut stage, &|_| None).unwrap();
    let before = export::export(&stage, &Default::default());
    let mut after = before.clone();
    fn first_layer(trees: &mut [bae_model::PrimTree]) -> Option<&mut bae_model::PrimTree> {
        trees.iter_mut().find_map(|t| {
            let solid = t
                .spec
                .prim_type
                .as_ref()
                .is_some_and(|p| p.as_str() == "Layer")
                && t.spec
                    .attrs
                    .get("kind")
                    .and_then(|a| a.value.as_ref())
                    .and_then(bae_model::Value::as_str)
                    .is_none_or(|k| k == "solid");
            if solid {
                Some(t)
            } else {
                first_layer(&mut t.children)
            }
        })
    }
    first_layer(&mut after.prims)
        .unwrap()
        .children
        .push(t27_styles_of("every property"));
    let defs = aep::effect_definitions(&ae).unwrap();
    let lookup = |m: &str| defs.get(m).cloned();
    let edited = aep::encode_edits(&ae, &before, &after, &lookup).unwrap();
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join("t2_styles_edited.aep"), &edited).unwrap();
    }
    let fresh = aep::encode(&after, &lookup).unwrap();
    let (mut original, mut patched, mut new) = (vec![], vec![], vec![]);
    style_groups(&top(&ae), &mut original);
    style_groups(&top(&edited), &mut patched);
    style_groups(&top(&fresh), &mut new);
    assert_eq!(original.len(), patched.len());
    let changed: Vec<usize> = (0..original.len())
        .filter(|&i| original[i] != patched[i])
        .collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
    let i = changed[0];
    let ours = new
        .iter()
        .find(|g| **g == patched[i])
        .expect("the new file's group");
    assert!(ours.len() > original[i].len());
}

/// With `BAE_NEW_AEP_OUT`, t27 as BAE writes it from its own layer styles
/// (`t27_styles.aep`), for After Effects to open and save
/// (tools/ae/README.md).
#[test]
fn new_aep_with_layer_styles_for_after_effects_to_save() {
    let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") else {
        return;
    };
    let ae = fixture("t27");
    let defs = aep::effect_definitions(&ae).unwrap();
    let lookup = |m: &str| defs.get(m).cloned();
    let bytes = aep::encode(&t27_with_bae_styles(), &lookup).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(Path::new(&out).join("t27_styles.aep"), bytes).unwrap();
}

/// What After Effects saved of BAE's t27 (`t27_styles.aep` in
/// `BAE_AE_SAVED_COPIES`, see `new_aep_with_layer_styles_for_after_effects_to_save`)
/// holds the Layer Styles groups AE wrote for t27 itself, byte for byte
/// (but the eases of linear keys, `without_eases`). Without the variable it
/// checks nothing (the copy is AE's file, kept out of the repository).
#[test]
fn what_ae_saves_of_bae_layer_styles_is_aes_own() {
    let Some(dir) = std::env::var_os("BAE_AE_SAVED_COPIES") else {
        return;
    };
    let copy = std::fs::read(Path::new(&dir).join("t27_styles.aep")).unwrap();
    let ae = fixture("t27");
    let (mut theirs, mut ours) = (vec![], vec![]);
    style_groups(&top(&ae), &mut theirs);
    style_groups(&top(&copy), &mut ours);
    assert_eq!(theirs.len(), ours.len());
    for (i, (a, b)) in theirs.iter().zip(&ours).enumerate() {
        let (a, b) = (without_eases(a), without_eases(b));
        let at = a.iter().zip(&b).position(|(x, y)| x != y);
        assert!(a == b, "layer {}: differs at {at:?}", i + 1);
    }
}

/// Each layer's record (`ldta`), in the file's order.
fn layer_records<'a>(nodes: &[Node<'a>], out: &mut Vec<&'a [u8]>) {
    for n in nodes {
        if n.kind == Some(*b"Layr") {
            out.extend(child(n, b"ldta").map(|c| c.data));
        } else {
            layer_records(&n.children, out);
        }
    }
}

/// Preserve Underlying Transparency (byte 103 bit 0), Bicubic sampling
/// (byte 37 bit 6) and frame blending (byte 39 bit 4; Pixel Motion: byte 37
/// bit 2) are where AE keeps them in each layer's record (t28).
#[test]
fn layer_switches_are_laid_out_as_ae() {
    let ae = fixture("t28");
    let bae = written_by_bae("t28", &ae);
    let (mut theirs, mut ours) = (vec![], vec![]);
    layer_records(&top(&ae), &mut theirs);
    layer_records(&top(&bae), &mut ours);
    assert_eq!(theirs.len(), 11);
    assert_eq!(theirs.len(), ours.len());
    let switches = |d: &[u8]| (d[37] & 0x44, d[39] & 0x10, d[103] & 1);
    let looks: Vec<_> = theirs.iter().map(|d| switches(d)).collect();
    assert!(looks.contains(&(0x44, 0x10, 1)), "{looks:?}");
    for (i, (a, b)) in theirs.iter().zip(&ours).enumerate() {
        assert_eq!(switches(a), switches(b), "layer {}", i + 1);
    }
}

/// Each PSD footage item's layer fields, in the file's order: its index in
/// the importer's options (`opti` 14) and the footage's (`sspc` 192),
/// Photoshop's id (`sspc` 188, `opti` 340 little-endian) and whether it
/// keeps the canvas's size (`sspc` 199), and the layer's name (after
/// `sspc`, which AE finds the layer by with the index). The whole file has
/// index -1.
type PsdFields = (i32, u32, u32, u32, u8, String);
fn psd_items(nodes: &[Node<'_>], out: &mut Vec<PsdFields>) {
    for n in nodes {
        if n.kind == Some(*b"Pin ")
            && let (Some(sspc), Some(opti)) = (child(n, b"sspc"), child(n, b"opti"))
            && opti.data.starts_with(b"8BPS")
        {
            let (s, o) = (sspc.data, opti.data);
            let be = |b: &[u8], at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap());
            let at = n.children.iter().position(|c| &c.id == b"sspc").unwrap();
            let name = n
                .children
                .get(at + 1)
                .filter(|c| &c.id == b"Utf8")
                .map_or(String::new(), |c| utf8(c.data));
            out.push((
                be(o, 14) as i32,
                be(s, 192),
                be(s, 188),
                u32::from_le_bytes(o[340..344].try_into().unwrap()),
                s[199],
                name,
            ));
        }
        psd_items(&n.children, out);
    }
}

/// One layer of a PSD as footage is written where AE keeps it (t29: the
/// PSD imported with its layers at the canvas's size and at their own, and
/// whole): the layer's index (a group's records counted), whether it keeps
/// the canvas's size. Photoshop's id BAE does not know when it has the
/// index (AE fills it in when it opens the project).
#[test]
fn psd_layers_are_laid_out_as_ae() {
    let ae = fixture("t29");
    let bae = written_by_bae("t29", &ae);
    let (mut theirs, mut ours) = (vec![], vec![]);
    psd_items(&top(&ae), &mut theirs);
    psd_items(&top(&bae), &mut ours);
    // The items' order in the file is not the point: sorted.
    let looks = |v: &[PsdFields]| -> Vec<(i32, u32, u8, String)> {
        let mut out: Vec<_> = v.iter().map(|f| (f.0, f.1, f.4, f.5.clone())).collect();
        out.sort();
        out
    };
    let item = |i: i32, canvas: u8, name: &str| (i, i as u32, canvas, name.to_owned());
    assert_eq!(
        looks(&theirs),
        [
            item(-1, 1, ""),
            item(0, 0, "red"),
            item(0, 1, "red"),
            item(2, 0, "green box"),
            item(2, 1, "green box"),
            item(4, 0, "blue bar"),
            item(4, 1, "blue bar"),
        ]
    );
    assert_eq!(looks(&theirs), looks(&ours));
}

/// Each Illustrator footage item's layer fields, sorted: its place (`sspc` 192, -1 for the
/// whole file), whether it is as large as the page (`sspc` 199), the sides it shows and the
/// name in the importer's options (`opti` 16, 68), and the name after `sspc`.
type ArtFields = (i32, u8, [i32; 4], String, String);
fn art_items(nodes: &[Node<'_>], out: &mut Vec<ArtFields>) {
    for n in nodes {
        if n.kind == Some(*b"Pin ")
            && let (Some(sspc), Some(opti)) = (child(n, b"sspc"), child(n, b"opti"))
            && opti.data.starts_with(b"TEXT")
        {
            let (s, o) = (sspc.data, opti.data);
            let be = |b: &[u8], at: usize| i32::from_be_bytes(b[at..at + 4].try_into().unwrap());
            let at = n.children.iter().position(|c| &c.id == b"sspc").unwrap();
            let after = n.children.get(at + 1).filter(|c| &c.id == b"Utf8");
            let end = o[68..].iter().position(|b| *b == 0).unwrap();
            out.push((
                be(s, 192),
                s[199],
                [16, 20, 24, 28].map(|at| be(o, at)),
                utf8(&o[68..68 + end]),
                after.map_or(String::new(), |c| utf8(c.data)),
            ));
        }
        art_items(&n.children, out);
    }
    out.sort();
}

/// One layer of an Illustrator file as footage is written where AE keeps it (art_layers).
#[test]
fn illustrator_layers_are_laid_out_as_ae() {
    let ae = fixture("art_layers");
    let bae = written_by_bae("art_layers", &ae);
    let (mut theirs, mut ours) = (vec![], vec![]);
    art_items(&top(&ae), &mut theirs);
    art_items(&top(&bae), &mut ours);
    assert_eq!(theirs.len(), 33);
    assert_eq!((theirs[0].0, theirs[0].3.as_str()), (-1, ""));
    assert_eq!(theirs, ours);
}

/// A PSD layer BAE keys by Photoshop's id (as BAE's own PSD import does)
/// is written with its index, which AE finds it by, looked up in the file;
/// with its file gone it is listed as what a new `.aep` cannot carry.
#[test]
fn psd_layers_keyed_by_id_are_written_with_their_index() {
    use bae_interop_psd::export::{Depth, Format, Node as PsdNode, Pixels, Raster, write_layered};
    let layer = |name: &str| PsdNode::Layer {
        name: name.into(),
        raster: Raster::empty(),
        opacity: 1.,
        blend: "normal".into(),
        visible: true,
    };
    // Top first; Photoshop's ids are 1, 2, 3 from the bottom.
    let format = Format {
        depth: Depth::Bits8,
        linear: false,
    };
    let psd = write_layered(
        2,
        1,
        format,
        &[layer("c"), layer("b"), layer("a")],
        Pixels::Rgba8(&[0; 8]),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("bae-psd-layers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("layers.psd");
    std::fs::write(&path, psd).unwrap();
    let ae = fixture("t29");
    let file = Path::new("/nonexistent/t29.aep");
    let doc = bae_interop_ae::read_project_bytes(file, &ae).unwrap();
    let mut stage = Stage::new();
    bae_interop_ae::open_document_into(&doc, file, &mut stage, &|_| None).unwrap();
    let mut doc = export::export(&stage, &Default::default());
    fn psd_assets(trees: &mut [bae_model::PrimTree], out: &mut Vec<*mut bae_model::PrimTree>) {
        for t in trees {
            if t.spec.attrs.contains_key(bae_model::psd::LayerImage::KEY) {
                out.push(t);
            }
            psd_assets(&mut t.children, out);
        }
    }
    let mut assets = vec![];
    psd_assets(&mut doc.prims, &mut assets);
    assert_eq!(assets.len(), 6);
    // SAFETY: one prim of `doc`, used alone.
    let asset = unsafe { &mut *assets[0] };
    let set = |a: &mut bae_model::PrimTree, k: &str, v: bae_model::Value| {
        a.spec
            .attrs
            .insert(k.into(), bae_model::AttrSpec::with_value(v));
    };
    set(
        asset,
        "file:original",
        bae_model::Value::String(path.to_string_lossy().into()),
    );
    set(
        asset,
        bae_model::psd::LayerImage::KEY,
        bae_model::Value::Int(2),
    );
    let defs = aep::effect_definitions(&ae).unwrap();
    let lookup = |m: &str| defs.get(m).cloned();
    assert_eq!(aep::unwritable(&doc, &lookup), []);
    let bytes = aep::encode(&doc, &lookup).unwrap();
    let mut items = vec![];
    psd_items(&top(&bytes), &mut items);
    // Id 2 is the second layer from the bottom: index 1, named "b" in the
    // file (not as the asset was).
    assert!(items.contains(&(1, 1, 2, 2, 1, "b".into())), "{items:?}");
    // The file gone: the index of no layer, and the layer's name, by which AE
    // finds it when the index is wrong.
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(aep::unwritable(&doc, &lookup), []);
    let bytes = aep::encode(&doc, &lookup).unwrap();
    let mut items = vec![];
    psd_items(&top(&bytes), &mut items);
    let gone = items.iter().filter(|i| i.0 == 9999 && i.3 == 2);
    assert_eq!(gone.count(), 1, "{items:?}");
}

/// BAE keeps only what was set: a property with nothing but an expression
/// is written with the default under it (`missing value for ADBE Rotate Z`:
/// a new layer with a wiggle on its rotation could not be saved).
#[test]
fn a_property_with_only_an_expression_has_its_default() {
    use bae_model::{AttrSpec, Expression, PrimTree, schema};
    fn only_expressions(t: &mut PrimTree, n: &mut usize) {
        if let Some(ty) = &t.spec.prim_type {
            for def in schema::attr_defs(ty) {
                let animated =
                    (t.spec.attrs.get(def.name)).is_some_and(|a| !a.keyframes.is_empty());
                if def.animatable && !animated && def.default.to_value().is_some() {
                    let a = AttrSpec {
                        expression: Some(Expression::new("value")),
                        ..AttrSpec::default()
                    };
                    t.spec.attrs.insert(def.name.into(), a);
                    *n += 1;
                }
            }
        }
        t.children.iter_mut().for_each(|c| only_expressions(c, n));
    }
    for name in ["t4", "t7"] {
        let ae = fixture(name);
        let file = Path::new("/nonexistent").join(format!("{name}.aep"));
        let doc = bae_interop_ae::read_project_bytes(&file, &ae).unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, &file, &mut stage, &|_| None).unwrap();
        let defs = aep::effect_definitions(&ae).unwrap();
        let mut trees = stage.flatten();
        let mut n = 0;
        trees.iter_mut().for_each(|t| only_expressions(t, &mut n));
        assert!(n > 100, "{name}: {n}");
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::system();
        for tree in trees {
            let path = bae_model::PrimPath::new(&format!("/{}", tree.name)).unwrap();
            let op = bae_model::Op::RestorePrim {
                path,
                tree,
                index: None,
            };
            stage
                .transact::<_, bae_model::ModelError>(&author, "fixture", |tx| tx.apply(op))
                .unwrap();
        }
        let doc = export::export(&stage, &Default::default());
        aep::encode(&doc, &|m: &str| defs.get(m).cloned()).unwrap();
    }
}

/// AE 26's 3D shapes (build_meshes.jsx): their options, materials and
/// compositing options, and their layer headers.
#[test]
fn mesh_layers_are_laid_out_as_ae() {
    let (compared, ours) = compare("meshes");
    assert!(compared >= 80, "{compared} streams compared");
    assert!(ours.keys().any(|p| p.contains("ADBE3D Base Color")));
    let theirs = fixture("meshes");
    let written = written_by_bae("meshes", &theirs);
    let (mut ae, mut bae) = (HashMap::new(), HashMap::new());
    layer_headers(&top(&theirs), &mut ae);
    layer_headers(&top(&written), &mut bae);
    let mut seen = 0;
    for (name, header) in &ae {
        let Some(ours) = bae.get(name).filter(|_| header[131] == 7) else {
            continue;
        };
        for at in [38, 39, 61, 99, 103, 131, 139] {
            assert_eq!(ours[at], header[at], "{name}: byte {at}");
        }
        assert_eq!(ours[40..44], header[40..44], "{name}: no source");
        seen += 1;
    }
    assert_eq!(seen, 6);
}

/// An image sequence is the frames AE recorded: all there were, or a part that
/// was asked for, also at another frame rate; written where AE has them.
#[test]
fn sequences_keep_their_frames() {
    let ae = fixture("sequence_range");
    let ranges = |bytes: &[u8]| {
        let file = Path::new("/nonexistent/sequence_range.aep");
        let doc = bae_interop_ae::read_project_bytes(file, bytes).unwrap();
        let mut stage = Stage::new();
        bae_interop_ae::open_document_into(&doc, file, &mut stage, &|_| None).unwrap();
        let mut out: Vec<_> = stage
            .traverse()
            .iter()
            .filter_map(|p| {
                let view = stage.prim(p)?;
                let range = bae_model::asset::sequence_range(&view)?;
                let name = view.value("name")?.as_str()?.to_owned();
                Some((
                    range,
                    bae_model::asset::sequence_part(&view).is_some(),
                    name,
                ))
            })
            .collect();
        out.sort_unstable();
        out
    };
    // (As AE's Project panel and expressions name them.)
    let want = [
        ((1, 8), false, "s_[0001-0008].png".to_owned()),
        ((1, 8), false, "s_[0001-0008].png".to_owned()),
        ((3, 6), true, "s_{0003-0006}.png".to_owned()),
        ((5, 8), true, "s_{0005-0008}.png".to_owned()),
    ];
    assert_eq!(ranges(&ae), want);
    assert_eq!(ranges(&written_by_bae("sequence_range", &ae)), want);
    compare("sequence_range");
}

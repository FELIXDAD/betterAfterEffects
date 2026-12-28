//! What moves in an opened AE project (items into a folder, layers into a new
//! comp) keeps everything when it is saved as an AE project again. What did
//! not change is taken from the file, so it has to go where its item or layer
//! goes: a comp dragged into a folder once lost its effects, footage its file.

use super::*;
use std::collections::BTreeMap;

fn open(file: &Path) -> Ui {
    let mut h = gui();
    h.state_mut().dialogs.open.push_back(Some(file.to_owned()));
    h.state_mut().invoke(Invocation::new(ids::OPEN_PROJECT));
    settle(&mut h);
    assert!(
        h.state().dialogs.errors.is_empty(),
        "{:?}",
        h.state().dialogs.errors
    );
    h
}

/// What each prim says, by its path.
fn everything(stage: &Stage) -> BTreeMap<String, Vec<String>> {
    let prims = stage.traverse().into_iter();
    prims
        .map(|p| {
            let view = stage.prim(&p).unwrap();
            let attrs = view.attr_names().into_iter();
            let attrs = attrs.map(|a| format!("{a}: {:?}", view.attr(a)));
            (p.to_string(), attrs.collect())
        })
        .collect()
}

/// AE's ids of what is in the AE project `file`, as [`everything`] has them.
fn ids_in(file: &Path) -> Vec<String> {
    let stage = everything(open(file).state().stage());
    let attrs = stage.into_values().flatten();
    attrs.filter(|a| a.starts_with("ae_id: ")).collect()
}

/// Saves `h`'s project as `file` and opens that: what is not as it was.
/// `theirs`: AE's own ids ([`ids_in`]), which stay; what was made since has
/// another one in the file when AE has that for one of a comp's views.
/// A layer is the one with its id, whatever its path ([`with_paths_of`]).
fn lost(h: &mut Ui, theirs: &[String], file: &Path) -> Vec<String> {
    let doc = &mut h.state_mut().doc;
    if let Err(e) = doc.save_a_copy(file) {
        // Said, and nothing is lost.
        let e = format!("{e:#}");
        assert!(e.contains("cannot be saved as an AE project yet"), "{e}");
        return Vec::new();
    }
    // For After Effects to open (`tools/ae/open_all.jsx`).
    if let Some(keep) = std::env::var_os("BAE_MOVES_KEEP") {
        let kind = std::thread::current().name().unwrap_or("").len();
        let name = file.file_name().unwrap().to_str().unwrap();
        std::fs::copy(file, Path::new(&keep).join(format!("{kind}-{name}"))).unwrap();
    }
    let back = open(file);
    let mut lost = differs(h.state().stage(), back.state().stage());
    lost.retain(|l| {
        let id = l.find(" ae_id: ").map(|at| &l[at + 1..]);
        id.is_none_or(|id| theirs.iter().any(|t| t == id))
    });
    lost
}

/// What `sent` says and `back` does not, and what is new there.
fn differs(sent: &Stage, back: &Stage) -> Vec<String> {
    let sent = everything(sent);
    let back = with_paths_of(&sent, everything(back));
    let mut out = Vec::new();
    for (path, attrs) in &sent {
        match back.get(path) {
            None => out.push(format!("{path} is gone")),
            Some(there) => {
                let gone = attrs.iter().filter(|a| !there.contains(a));
                out.extend(gone.map(|a| format!("{path} {a}")));
            }
        }
    }
    let new = back.keys().filter(|p| !sent.contains_key(*p));
    out.extend(new.map(|p| format!("{p} is new")));
    out
}

/// `back` with the layers' paths of `sent`. A path has a number after the name
/// when another layer of the comp has the same one. That is not in the file, so
/// it is gone once the other layer is in another comp: `s_2` comes back as `s`.
/// AE's id says which layer it is.
fn with_paths_of(
    sent: &BTreeMap<String, Vec<String>>,
    back: BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    let id = |attrs: &[String]| attrs.iter().find(|a| a.starts_with("ae_id: ")).cloned();
    let folder = |path: &str| path.rfind('/').map(|at| path[..at].to_owned());
    let mut renamed = Vec::new();
    for (path, attrs) in &back {
        let (Some(layers), Some(this)) = (folder(path), id(attrs)) else {
            continue;
        };
        if !layers.ends_with("/layers")
            || sent.get(path).and_then(|a| id(a)).as_ref() == Some(&this)
        {
            continue;
        }
        let was = sent.iter().find(|(p, attrs)| {
            folder(p).as_ref() == Some(&layers) && id(attrs).as_ref() == Some(&this)
        });
        if let Some((was, _)) = was {
            renamed.push((path.clone(), was.clone()));
        }
    }
    if renamed.is_empty() {
        return back;
    }
    // All at once: one may have the path another one had.
    let as_sent = |text: &str| {
        let mut text = text.to_owned();
        for (i, (is, _)) in renamed.iter().enumerate() {
            text = with_path(&text, is, &format!("\0{i}\0"));
        }
        for (i, (_, was)) in renamed.iter().enumerate() {
            text = text.replace(&format!("\0{i}\0"), was);
        }
        text
    };
    back.iter()
        .map(|(path, attrs)| {
            let attrs = attrs.iter().map(|a| as_sent(a)).collect();
            (as_sent(path), attrs)
        })
        .collect()
}

/// `text` with `to` for the path `from`, also where that is the beginning of
/// the path of something in it.
fn with_path(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(from) {
        let (before, after) = (&rest[..at], &rest[at + from.len()..]);
        let longer = after.starts_with(|c: char| c.is_alphanumeric() || c == '_');
        out.push_str(before);
        out.push_str(if longer { from } else { to });
        rest = after;
    }
    out + rest
}

fn projects(dir: &Path) -> Vec<PathBuf> {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/bae-interop-ae/tests/aep");
    let mut all = Vec::new();
    for f in std::fs::read_dir(from).unwrap().flatten() {
        let name = f.file_name().into_string().unwrap();
        let Some(name) = name.strip_suffix(".gz").filter(|n| n.ends_with(".aep")) else {
            continue;
        };
        let to = dir.join(name);
        let packed = std::fs::File::open(f.path()).unwrap();
        let mut out = std::fs::File::create(&to).unwrap();
        std::io::copy(&mut flate2::read::GzDecoder::new(packed), &mut out).unwrap();
        all.push(to);
    }
    all.sort();
    all
}

/// Opened and saved, nothing changed: the same file, byte for byte. One of an older
/// After Effects is converted when it is opened, as After Effects does: what is saved is
/// that file as one of 26, and nothing else is different.
#[test]
fn a_project_nothing_was_changed_in_is_the_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut count, mut older) = (0, 0);
    for file in projects(dir.path()) {
        let mut h = open(&file);
        let to = file.with_extension("again.aep");
        h.state_mut().doc.save_a_copy(&to).unwrap();
        let was = std::fs::read(&file).unwrap();
        let converted = bae_interop_ae::aep::current(&was);
        older += usize::from(converted.is_some());
        let expected = converted.unwrap_or(was);
        assert!(std::fs::read(&to).unwrap() == expected, "{file:?}");
        count += 1;
    }
    assert!(count > 60 && older > 0, "{count}, {older} older");
}

#[test]
fn items_dragged_into_a_folder_keep_what_ae_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let (mut moved, mut bad) = (0, Vec::new());
    for file in projects(dir.path()) {
        let name = file.file_stem().unwrap().to_str().unwrap().to_owned();
        let mut h = open(&file);
        let root = bae_model::PrimPath::root();
        let stage = h.state().stage();
        let items: Vec<_> = (stage.children(&root).into_iter())
            .filter(|p| {
                let view = stage.prim(p).unwrap();
                view.is_a(&bae_model::PrimType::COMP) || view.is_a(&bae_model::PrimType::ASSET)
            })
            .collect();
        moved += items.len();
        let mut run = |id: &str, params| {
            let doc = &mut h.state_mut().doc;
            let done = doc.run(&Invocation::with_params(id, params));
            assert!(matches!(done, Outcome::Changed), "{name}: {id}");
        };
        run("folder.create", serde_json::json!({"name": "Here"}));
        run(
            "item.move",
            serde_json::json!({"items": items, "folder": "/Here"}),
        );
        let to = dir.path().join(format!("{name}-moved.aep"));
        let lost = lost(&mut h, &ids_in(&file), &to);
        if !lost.is_empty() {
            bad.push(format!("{name}:\n  {}", lost.join("\n  ")));
        }
    }
    assert!(moved > 60, "{moved}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn pre_composed_layers_keep_what_ae_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let (mut moved, mut bad) = (0, Vec::new());
    for file in projects(dir.path()) {
        let name = file.file_stem().unwrap().to_str().unwrap().to_owned();
        let mut h = open(&file);
        for comp in bae_motion::query::comps(h.state().stage()) {
            let layers = bae_motion::query::comp_layers(h.state().stage(), &comp);
            // The upper half of them: what the others refer to moves away.
            let layers = &layers[..layers.len().div_ceil(2)];
            let doc = &mut h.state_mut().doc;
            let params = serde_json::json!({"layers": layers, "mode": "move"});
            let done = doc.run(&Invocation::with_params("layer.precompose", params));
            if matches!(done, Outcome::Changed) {
                moved += layers.len();
            }
        }
        settle(&mut h);
        let to = dir.path().join(format!("{name}-moved.aep"));
        let mut lost = lost(&mut h, &ids_in(&file), &to);
        // What a comp publishes, or tracks to, of a layer that is in another
        // comp now has no place in an AE project.
        lost.retain(|l| !l.contains("essential") && !l.contains("target_property"));
        if !lost.is_empty() {
            bad.push(format!("{name}:\n  {}", lost.join("\n  ")));
        }
    }
    assert!(moved > 100, "{moved}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The first of two layers of one name goes into another comp. In the file the
/// second one is the only one of that name, so its path is another one when it
/// is opened without the names BAE keeps there (as from AE, had it dropped them).
/// Its child, the layer it is the matte of and the expressions that read it still
/// mean this layer, at either path.
#[test]
fn what_refers_to_a_layer_finds_it_under_another_path() {
    use serde_json::{Value as Json, json};
    let dir = tempfile::tempdir().unwrap();
    let mut h = gui();
    let mut run = |id: &str, params: Json| {
        let doc = &mut h.state_mut().doc;
        let (done, output) = doc.run_with_output(&Invocation::with_params(id, params));
        assert!(matches!(done, Outcome::Changed), "{id}: {done:?}");
        output["path"].clone()
    };
    let comp = run(
        "comp.create",
        json!({"name": "Comp", "width": 240, "height": 160, "fps": 25, "duration": 705_600_000}),
    );
    let mut solid = |name: &str, turned: f64| {
        let layer = run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "name": name, "color": [0.9, 0.3, 0.1, 1.0], "size": [120, 90]}),
        );
        run(
            "attr.set",
            json!({"path": layer, "attr": "transform:rotation", "value": {"type": "float", "value": turned}}),
        );
        layer
    };
    let first = solid("Same", 10.0);
    let second = solid("Same", 25.0);
    let child = solid("Child", 0.0);
    let masked = solid("Masked", 0.0);
    // (From the top: these two, the masked one, the child, the second.)
    let by_number = solid("By number", 0.0);
    let by_name = solid("By name", 0.0);
    run(
        "layer.set_parent",
        json!({"layers": [child], "parent": second}),
    );
    run(
        "layer.set_track_matte",
        json!({"layers": [masked], "matte": "alpha", "source": second}),
    );
    for (layer, source) in [
        (&by_name, "thisComp.layer(\"Same\").transform.rotation"),
        (&by_number, "thisComp.layer(5).transform.rotation + 1"),
    ] {
        run(
            "attr.set_expression",
            json!({"path": layer, "attr": "transform:rotation", "source": source}),
        );
    }
    run(
        "layer.precompose",
        json!({"layers": [first], "mode": "move"}),
    );

    // The path of the second one, when all of them mean it.
    let meant = |stage: &Stage| {
        let comps = bae_motion::query::comps(stage);
        let named = |c: &&PrimPath| bae_motion::query::display_name_of(stage, c) == "Comp";
        let comp = comps.iter().find(named).unwrap();
        let mut eval = bae_anim::Evaluator::new();
        let done = eval.evaluate_comp(stage, comp, bae_model::Time(0)).unwrap();
        let layer = |name: &str| done.layers.iter().find(|l| &*l.name == name).unwrap();
        let same = layer("Same");
        assert_eq!(same.transform.rotation.z, 25.0);
        let path = |at: Option<usize>| done.layers[at.unwrap()].path.clone();
        assert_eq!(path(layer("Child").parent), same.path);
        assert_eq!(path(layer("Masked").track_matte_layer), same.path);
        assert_eq!(layer("By name").transform.rotation.z, 25.0);
        assert_eq!(layer("By number").transform.rotation.z, 26.0);
        same.path.clone()
    };
    let was = meant(h.state().stage());
    let file = dir.path().join("same.aep");
    h.state_mut().doc.save_a_copy(&file).unwrap();
    let back = open(&file);
    assert_eq!(was, meant(back.state().stage()));
    assert!(looks_different(h.state().stage(), back.state().stage()).is_empty());

    let mut bytes = std::fs::read(&file).unwrap();
    let names = b"bae:paths>";
    let at = bytes.windows(names.len()).position(|w| w == names).unwrap();
    bytes[at + 4] = b'x';
    let bare = dir.path().join("bare.aep");
    std::fs::write(&bare, bytes).unwrap();
    let back = open(&bare);
    let is = meant(back.state().stage());
    assert_ne!(was, is, "the same path: nothing was tried here");
    assert!(looks_different(h.state().stage(), back.state().stage()).is_empty());
}

/// Each comp goes in turn: the file is whole without it, whichever one was
/// open in AE when it was saved. (BAE reads past what is left of a comp that
/// is gone; After Effects does not open the file.)
#[test]
fn a_deleted_comp_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    for file in projects(dir.path()) {
        let name = file.file_stem().unwrap().to_str().unwrap().to_owned();
        // Those no other comp shows.
        let mut comps = {
            let h = open(&file);
            let stage = h.state().stage();
            let comps = bae_motion::query::comps(stage);
            let shown: Vec<_> = (comps.iter())
                .flat_map(|c| bae_motion::query::comp_layers(stage, c))
                .filter_map(|l| bae_motion::query::precomp_source(stage, &l))
                .collect();
            let mut comps = comps;
            comps.retain(|c| !shown.contains(c));
            comps
        };
        comps.truncate(3);
        for (at, comp) in comps.into_iter().enumerate() {
            let mut h = open(&file);
            let doc = &mut h.state_mut().doc;
            let params = serde_json::json!({ "paths": [comp] });
            let done = doc.run(&Invocation::with_params("item.delete", params));
            assert!(matches!(done, Outcome::Changed), "{name}: {comp} {done:?}");
            settle(&mut h);
            let to = dir.path().join(format!("{name}-without-{at}.aep"));
            lost(&mut h, &[], &to);
            let Ok(bytes) = std::fs::read(&to) else {
                continue;
            };
            assert_eq!(views_without_an_item(&bytes), 0, "{name}: {comp}");
        }
    }
}

/// Records of a viewer in the project's lists of items that follow no item, or
/// an item that has its own.
fn views_without_an_item(file: &[u8]) -> usize {
    fn count(mut bytes: &[u8], items: bool) -> usize {
        let mut found = 0;
        // What has followed the item so far.
        let mut after: Option<Vec<&[u8]>> = None;
        while bytes.len() > 8 {
            let size = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
            let (id, data) = (&bytes[..4], &bytes[8..8 + size]);
            match &data[..size.min(4)] {
                b"Item" if id == b"LIST" => {
                    after = Some(Vec::new());
                    found += count(&data[4..], false);
                }
                b"Fold" | b"Sfdr" if id == b"LIST" => found += count(&data[4..], true),
                _ if !items || id == b"LIST" || id == b"fdta" => {}
                _ => match &mut after {
                    Some(own) if id == b"fips" || !own.contains(&id) => own.push(id),
                    _ => found += 1,
                },
            }
            bytes = &bytes[(8 + size.next_multiple_of(2)).min(bytes.len())..];
        }
        found
    }
    let size = u32::from_be_bytes(file[4..8].try_into().unwrap()) as usize;
    count(&file[12..8 + size], false)
}

/// How the comps of `sent` and `back` look different, layer by layer, at a few
/// times: what is drawn, not how it is written. (Prims can have other names.)
pub(super) fn looks_different(sent: &Stage, back: &Stage) -> Vec<String> {
    let comps = |stage: &Stage| {
        let mut out = BTreeMap::<String, Vec<PrimPath>>::new();
        for c in bae_motion::query::comps(stage) {
            let name = bae_motion::query::display_name_of(stage, &c);
            out.entry(name).or_default().push(c);
        }
        out
    };
    let (ours, theirs) = (comps(sent), comps(back));
    let mut out = Vec::new();
    for (name, paths) in &ours {
        let others = theirs.get(name).map_or(&[][..], Vec::as_slice);
        if others.len() != paths.len() {
            out.push(format!("{name}: {} comps, {}", paths.len(), others.len()));
            continue;
        }
        // Of the same name: in which order is not said.
        for (a, b) in paths.iter().zip(others).filter(|_| paths.len() == 1) {
            let info = bae_motion::query::comp_info(sent, a).unwrap();
            for part in 0..3 {
                let time = bae_model::Time(info.duration.0 / 3 * part);
                let look = |stage: &Stage, comp| {
                    let mut eval = bae_anim::Evaluator::new();
                    let done = eval.evaluate_comp(stage, comp, time).unwrap();
                    let own = format!("name: comp\n{:#?}\n{:?}", done.motion_blur, done.bg_color);
                    let layers = done.layers.iter().map(|l| format!("{l:#?}"));
                    std::iter::once(own)
                        .chain(layers)
                        .map(|text| plain(&text))
                        .collect::<Vec<_>>()
                };
                let (a, b) = (look(sent, a), look(back, b));
                if a.len() != b.len() {
                    out.push(format!("{name}: {} layers, {}", a.len(), b.len()));
                    break;
                }
                for (a, b) in a.iter().zip(&b) {
                    let at = a.iter().zip(b).position(|(a, b)| a != b);
                    let at = at.or((a.len() != b.len()).then(|| a.len().min(b.len())));
                    if let Some(i) = at {
                        let line = |l: &[String]| l.get(i).cloned().unwrap_or_default();
                        let around = a[i.saturating_sub(3)..i].join(" ");
                        let who = a.iter().find(|l| l.starts_with("name:")).unwrap();
                        out.push(format!(
                            "{name}\t{who}\tpart {part}\t{around}\t{} | {}",
                            line(a),
                            line(b)
                        ));
                    }
                }
            }
        }
    }
    out
}

/// The lines of a layer, without paths, numbers to a thousandth.
fn plain(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    let number = |word: &str| match word.trim_end_matches(',').parse::<f64>() {
        Ok(n) if word.contains('.') => format!("{:.2}", (n * 100.0).round() / 100.0 + 0.0),
        _ => word.to_owned(),
    };
    lines
        .map(|l| match l.find('/') {
            Some(at) => l[..at].to_owned(),
            None => l.split(' ').map(number).collect::<Vec<_>>().join(" "),
        })
        .collect()
}

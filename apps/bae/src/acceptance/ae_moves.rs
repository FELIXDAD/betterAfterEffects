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
fn everything(h: &Ui) -> BTreeMap<String, Vec<String>> {
    let stage = h.state().stage();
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

/// Saves `h`'s project as `file` and opens that: what is not as it was.
fn lost(h: &mut Ui, file: &Path) -> Vec<String> {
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
    let (sent, back) = (everything(h), everything(&open(file)));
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
        let lost = lost(&mut h, &dir.path().join(format!("{name}-moved.aep")));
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
        let mut lost = lost(&mut h, &dir.path().join(format!("{name}-moved.aep")));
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
            lost(&mut h, &to);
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

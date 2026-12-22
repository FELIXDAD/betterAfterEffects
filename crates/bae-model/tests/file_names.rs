//! Sublayer IDs as file names (`docs/spec/sync.md` 4.1): a sublayer's files
//! are `sublayers/<id>.loro` and, in a shared folder, `updates/<id>/`. macOS,
//! Windows and most SMB shares ignore case and the Unicode normalization form
//! in file names, and Windows takes some names for devices.

use std::fs;
use std::io::{Read, Write};

use bae_model::{
    AuthorId, CommandRegistry, ModelError, PrimPath, Project, Stage, Sublayer, SublayerId,
};
use serde_json::{Value as Json, json};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn id(s: &str) -> SublayerId {
    SublayerId::new(s).unwrap()
}

fn run(reg: &CommandRegistry, stage: &mut Stage, cmd: &str, params: Json) {
    reg.execute(stage, &AuthorId::new("user:a").unwrap(), cmd, params)
        .unwrap_or_else(|e| panic!("{cmd}: {e}"));
}

/// A stage with `layers` (strongest first) above root, each holding a prim
/// of its own.
fn stage_with(reg: &CommandRegistry, layers: &[(&str, &str)]) -> Stage {
    let mut s = Stage::new();
    for (layer, prim) in layers.iter().rev() {
        run(reg, &mut s, "sublayer.create", json!({"id": layer}));
        run(
            reg,
            &mut s,
            "sublayer.set_edit_target",
            json!({"id": layer}),
        );
        run(
            reg,
            &mut s,
            "prim.create",
            json!({"path": prim, "prim_type": "Folder"}),
        );
    }
    s
}

#[test]
fn sublayer_ids_naming_the_same_files_are_refused() {
    // Case beyond ASCII, and the same text in two normalization forms: a
    // precomposed Hangul syllable and its jamo, `が` and `か` with a
    // combining voiced mark (where that is a valid ID).
    let pairs = [
        ("fx/Ä", "fx/ä"),
        ("fx/ÉCLAIR", "fx/éclair"),
        ("fx/\u{D55C}", "fx/\u{1112}\u{1161}\u{11AB}"),
        ("fx/\u{304C}", "fx/\u{304B}\u{3099}"),
    ];
    let mut checked = 0;
    for (first, second) in pairs {
        let Ok(second) = SublayerId::new(second) else {
            continue;
        };
        checked += 1;
        let first = id(first);
        let mut s = Stage::new();
        s.create_sublayer(first.clone(), 0).unwrap();
        // Made here or arriving from elsewhere: refused, naming the one the
        // stage has.
        let err = s.create_sublayer(second.clone(), 0).unwrap_err();
        assert!(
            matches!(&err, ModelError::SublayerExists(e) if *e == first),
            "{err}"
        );
        let err = s
            .insert_sublayer(Sublayer::new(second.clone()), 0)
            .unwrap_err();
        assert!(
            matches!(&err, ModelError::SublayerExists(e) if *e == first),
            "{err}"
        );
        assert_eq!(s.sublayer_sharing_files(&second), Some(&first));
        let err = Stage::from_sublayers(vec![Sublayer::new(first.clone()), Sublayer::new(second)])
            .unwrap_err();
        assert!(matches!(err, ModelError::SublayerExists(_)), "{err}");
    }
    assert!(checked >= 3, "{checked}");
    // Different files: fine, also below a folder that differs in case only.
    let mut s = Stage::new();
    for ok in ["fx/a", "fx/b", "Anim/x", "anim/y", "fx/ä2"] {
        s.create_sublayer(id(ok), 0).unwrap();
    }
    assert_eq!(s.sublayer_sharing_files(&id("fx/c")), None);
}

#[test]
fn new_sublayers_named_like_windows_devices_are_refused() {
    for bad in [
        "con", "CON", "anim/nul", "Aux/shot", "prn", "com1", "COM9", "lpt0", "com¹", "lpt³",
    ] {
        let mut s = Stage::new();
        let err = s.create_sublayer(id(bad), 0).unwrap_err();
        assert!(matches!(err, ModelError::DeviceName { .. }), "{bad}: {err}");
        // The command says so too.
        let reg = CommandRegistry::with_builtins();
        let err = reg
            .execute(
                &mut s,
                &AuthorId::new("user:a").unwrap(),
                "sublayer.create",
                json!({"id": bad}),
            )
            .unwrap_err();
        assert!(err.to_string().contains("device name"), "{bad}: {err}");
    }
    for ok in [
        "console",
        "nul2",
        "com10",
        "lpt",
        "comx",
        "anim/connie",
        "aux_fx",
    ] {
        Stage::new().create_sublayer(id(ok), 0).unwrap();
    }
    // One made elsewhere (an earlier version, a collaborator) is taken as it
    // is: refusing it would lose its edits.
    let mut s = Stage::new();
    s.insert_sublayer(Sublayer::new(id("con")), 0).unwrap();
}

/// What an earlier version (which compared IDs in ASCII only) could leave:
/// `fx/Ä` and `fx/ä` in one project. In a `.bae` folder on macOS or Windows
/// both were the one file `sublayers/fx/ä.loro`, so both layers showed what
/// was saved last. It opens with that file loaded once.
#[test]
fn a_project_listing_one_file_under_two_spellings_opens_with_it_once() {
    let reg = CommandRegistry::with_builtins();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    let mut project = Project::from_stage(stage_with(&reg, &[("fx/ä", "/glow")]));
    project.save_as_folder(&dir).unwrap();
    let manifest_path = dir.join("project.json");
    let mut manifest: Json = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["layer_stack"] = json!(["fx/ä", "fx/Ä", "root"]);
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    // Where file names keep case apart (Linux), it is a file of its own.
    let other = dir.join("sublayers/fx/Ä.loro");
    if !other.exists() {
        fs::copy(dir.join("sublayers/fx/ä.loro"), &other).unwrap();
    }

    let mut opened = Project::open(&dir).unwrap();
    assert_eq!(opened.stage.layer_stack(), [id("fx/ä"), id("root")]);
    assert_eq!(opened.skipped_sublayers(), [id("fx/Ä")]);
    assert!(
        opened
            .stage
            .sublayer(&id("fx/ä"))
            .unwrap()
            .has_spec(&p("/glow"))
    );
    // Saved: listed once, and the skipped layer's file is not removed.
    opened.save().unwrap();
    assert!(other.exists());
    let reopened = Project::open(&dir).unwrap();
    assert_eq!(reopened.stage.layer_stack(), [id("fx/ä"), id("root")]);
    assert!(reopened.skipped_sublayers().is_empty());
    assert!(
        reopened
            .stage
            .sublayer(&id("fx/ä"))
            .unwrap()
            .has_spec(&p("/glow"))
    );
}

/// In a `.baez` the two spellings were entries of their own, with different
/// edits. The second is not loaded either (the stage would put both into
/// one folder when saved or shared as one), but a save keeps its entry.
#[test]
fn a_package_keeps_the_snapshot_of_a_layer_it_did_not_load() {
    let reg = CommandRegistry::with_builtins();
    let tmp = tempfile::tempdir().unwrap();
    let baez = tmp.path().join("Film.baez");
    let mut project = Project::from_stage(stage_with(&reg, &[("fx/Ä", "/upper")]));
    project.write_baez(&baez, &[]).unwrap();
    let lower = stage_with(&reg, &[("fx/ä", "/lower")]);
    let lower_bytes = lower
        .sublayer(&id("fx/ä"))
        .unwrap()
        .export_snapshot()
        .unwrap();
    // Rewrite the package as the earlier version would have: both listed,
    // both stored.
    let mut entries = Vec::new();
    {
        let mut zip = zip::ZipArchive::new(fs::File::open(&baez).unwrap()).unwrap();
        for i in 0..zip.len() {
            let mut e = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            e.read_to_end(&mut bytes).unwrap();
            entries.push((e.name().unwrap().into_owned(), bytes));
        }
    }
    let mut out = zip::ZipWriter::new(fs::File::create(&baez).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in &entries {
        let bytes = if name == "project.json" {
            let mut m: Json = serde_json::from_slice(bytes).unwrap();
            m["layer_stack"] = json!(["fx/Ä", "fx/ä", "root"]);
            serde_json::to_vec(&m).unwrap()
        } else {
            bytes.clone()
        };
        out.start_file(name.as_str(), options).unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.start_file("sublayers/fx/ä.loro", options).unwrap();
    out.write_all(&lower_bytes).unwrap();
    out.finish().unwrap();

    let mut opened = Project::open(&baez).unwrap();
    assert_eq!(opened.stage.layer_stack(), [id("fx/Ä"), id("root")]);
    assert_eq!(opened.skipped_sublayers(), [id("fx/ä")]);
    assert!(
        opened
            .stage
            .sublayer(&id("fx/Ä"))
            .unwrap()
            .has_spec(&p("/upper"))
    );
    opened.save().unwrap();
    let mut zip = zip::ZipArchive::new(fs::File::open(&baez).unwrap()).unwrap();
    let mut kept = Vec::new();
    zip.by_name("sublayers/fx/ä.loro")
        .unwrap()
        .read_to_end(&mut kept)
        .unwrap();
    assert_eq!(kept, lower_bytes);
    let reopened = Project::open(&baez).unwrap();
    assert_eq!(reopened.stage.layer_stack(), [id("fx/Ä"), id("root")]);
}

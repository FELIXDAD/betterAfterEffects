//! A project is one file (`.bae`, `.baez`): what a save keeps, merges and
//! replaces, and a `.bae` folder of an earlier version turned into one.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use bae_model::project::{SideFolder, file_id, files_not_in, team_folder, write_side_docs};
use bae_model::{
    AssetFile, AssetResolver, AuthorId, BaezAsset, CommandRegistry, PrimPath, Project,
    ProjectError, Resolution, SideDocs, SublayerId, WriteJob, loro::LoroDoc,
};
use serde_json::json;

fn id(s: &str) -> SublayerId {
    SublayerId::new(s).unwrap()
}

fn make(project: &mut Project, layer: &str, path: &str) {
    project.stage.set_edit_target(&id(layer)).unwrap();
    CommandRegistry::with_builtins()
        .execute(
            &mut project.stage,
            &AuthorId::new("user:a").unwrap(),
            "prim.create",
            json!({"path": path, "prim_type": "Comp"}),
        )
        .unwrap();
}

fn has(project: &Project, path: &str) -> bool {
    project.stage.has_prim(&PrimPath::new(path).unwrap())
}

/// In the test binary `at_end` every save is written at the end of the file.
/// Whether it is this one.
fn saves() -> bool {
    let binary = std::env::current_exe().unwrap();
    let name = binary.file_name().unwrap().to_string_lossy();
    let at_end = name.starts_with("at_end");
    if at_end {
        bae_model::project::write_at_end_from(0);
    }
    at_end
}

fn project(path: &Path, comp: &str) -> Project {
    let mut p = Project::new();
    make(&mut p, "root", comp);
    p.save_as(path).unwrap();
    p
}

fn entry(file: &Path, name: &str) -> Option<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(file).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name(name).ok()?.read_to_end(&mut bytes).unwrap();
    Some(bytes)
}

/// Every entry is intact (its checksum is read through).
fn check(file: &Path) {
    let mut zip = zip::ZipArchive::new(fs::File::open(file).unwrap()).unwrap();
    for i in 0..zip.len() {
        std::io::copy(&mut zip.by_index(i).unwrap(), &mut std::io::sink()).unwrap();
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_bae_is_one_file_and_its_relative_paths_start_at_it() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let path = root.join("Film.bae");
    let mut p = project(&path, "/A");
    assert!(path.is_file());
    assert_eq!(names(&root), ["Film.bae"]);
    let first = file_id(&path).expect("an ID");
    make(&mut p, "root", "/B");
    p.save().unwrap();
    let opened = Project::open(&path).unwrap();
    assert!(has(&opened, "/A") && has(&opened, "/B"));
    assert_eq!(
        file_id(&path),
        Some(first.clone()),
        "the same through saves"
    );

    // Another place is another project.
    let copy = root.join("Copy.bae");
    p.save_as(&copy).unwrap();
    assert_ne!(file_id(&copy), Some(first));

    // As in a `.bae` folder: from the project itself.
    fs::create_dir(root.join("footage")).unwrap();
    fs::write(root.join("footage/a.mov"), b"aaaa").unwrap();
    let base = opened.base_dir().unwrap();
    let mut file = AssetFile::from_path(&root.join("footage/a.mov"), Some(base), false).unwrap();
    assert_eq!(file.relative.as_deref(), Some("../footage/a.mov"));
    file.original = "/elsewhere/a.mov".into();
    let resolver = AssetResolver::new(Some(base.to_owned()), Vec::new());
    assert_eq!(
        resolver.resolve(&file),
        Resolution::Relative(root.join("footage").join("a.mov"))
    );
}

/// A package with much footage is copied as it is and written at its end: the
/// footage stays byte for byte and in place, and the file does not grow.
#[test]
fn saving_a_large_package_writes_only_its_end() {
    let at_end = saves();
    let tmp = tempfile::tempdir().unwrap();
    let clip = tmp.path().join("clip.mov");
    let bytes: Vec<u8> = (0..5_000_000u32).map(|i| (i * 31 % 251) as u8).collect();
    fs::write(&clip, &bytes).unwrap();
    let path = tmp.path().join("Film.baez");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    p.write_baez(
        &path,
        &[BaezAsset {
            name: "assets/clip.mov".into(),
            source: clip,
        }],
    )
    .unwrap();
    let mut p = Project::open(&path).unwrap();
    let mut sizes = Vec::new();
    for i in 0..4 {
        if i == 3 {
            // Smaller than before: nothing is left behind the directory.
            p.stage.remove_sublayer(&id("extra")).unwrap();
        }
        make(&mut p, "root", &format!("/C{i}"));
        if i == 0 {
            p.stage.create_sublayer(id("extra"), 0).unwrap();
            for k in 0..300 {
                make(&mut p, "extra", &format!("/X{k}"));
            }
        }
        p.save().unwrap();
        sizes.push(fs::metadata(&path).unwrap().len());
        check(&path);
        assert_eq!(entry(&path, "assets/clip.mov").as_ref(), Some(&bytes));
        assert!(has(&Project::open(&path).unwrap(), &format!("/C{i}")));
    }
    if !at_end {
        // (There what is not needed any more stays until the file is put in
        // order.)
        assert!(sizes[3] < sizes[0], "{sizes:?}");
        assert!(sizes[2] < sizes[0] + 2_000, "{sizes:?}");
    }
    assert_eq!(names(tmp.path()), ["Film.baez", "clip.mov"]);
}

/// Two people have the file open and save one after the other, the second
/// without having got the first one's edits: the file has both, and the
/// sublayer the first one made.
#[test]
fn a_save_keeps_what_someone_else_saved_meanwhile() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    project(&path, "/A");
    let mut alice = Project::open(&path).unwrap();
    let mut bob = Project::open(&path).unwrap();
    make(&mut alice, "root", "/Alice");
    alice.stage.create_sublayer(id("fx"), 0).unwrap();
    make(&mut alice, "fx", "/AliceFx");
    alice.save().unwrap();
    make(&mut bob, "root", "/Bob");
    bob.save().unwrap();
    let opened = Project::open(&path).unwrap();
    for comp in ["/A", "/Alice", "/AliceFx", "/Bob"] {
        assert!(has(&opened, comp), "{comp}");
    }
    assert_eq!(opened.stage.layer_stack(), [id("fx"), id("root")]);

    // Alice removes her sublayer: it stays removed.
    alice.stage.remove_sublayer(&id("fx")).unwrap();
    alice.save().unwrap();
    assert_eq!(
        Project::open(&path).unwrap().stage.layer_stack(),
        [id("root")]
    );

    // Another project put at this path is not replaced.
    let other = tmp.path().join("Other.bae");
    project(&other, "/Other");
    fs::rename(&other, &path).unwrap();
    assert!(matches!(bob.save(), Err(ProjectError::OtherProject(p)) if p == path));
    assert!(has(&Project::open(&path).unwrap(), "/Other"));
    assert_eq!(names(tmp.path()), ["Film.bae"]);
}

fn side(index: &LoroDoc, branches: &[(&str, &LoroDoc)]) -> SideDocs {
    SideDocs {
        index: ("history.loro".into(), index.clone()),
        folder: Some(SideFolder {
            path: "branches/".into(),
            listed: branches.iter().map(|(b, _)| (*b).to_owned()).collect(),
        }),
        docs: branches
            .iter()
            .map(|(b, d)| (format!("branches/{b}/root.loro"), (*d).clone()))
            .collect(),
    }
}

fn note(doc: &LoroDoc, text: &str) {
    doc.get_text("t").insert(0, text).unwrap();
    doc.commit();
}

/// Named versions and branches are in the file too. A save that does not
/// know them leaves them; one that does writes them and drops the branches
/// that are gone.
#[test]
fn versions_and_branches_stay_in_the_file() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    for folder in [false, true] {
        let path = tmp.path().join(format!("Film{folder}.bae"));
        let mut p = Project::new();
        make(&mut p, "root", "/A");
        if folder {
            p.save_as_folder(&path).unwrap();
        } else {
            p.save_as(&path).unwrap();
        }
        let read = |name: &str| {
            if folder {
                fs::read(path.join(name)).ok()
            } else {
                entry(&path, name)
            }
        };
        let (index, a, b) = (LoroDoc::new(), LoroDoc::new(), LoroDoc::new());
        note(&index, "a and b");
        note(&a, "a");
        note(&b, "b");
        write_side_docs(&path, &side(&index, &[("a", &a), ("b", &b)])).unwrap();
        assert!(read("branches/b/root.loro").is_some());
        assert!(has(&Project::open(&path).unwrap(), "/A"));

        make(&mut p, "root", "/B");
        p.save().unwrap();
        assert!(read("history.loro").is_some() && read("branches/a/root.loro").is_some());

        note(&index, "b is deleted; ");
        let saved = p
            .contents()
            .with_side_docs(side(&index, &[("a", &a)]))
            .write(&path, WriteJob::default())
            .unwrap();
        p.saved(&saved);
        assert_eq!(saved.versions["history.loro"], index.oplog_vv());
        assert!(read("branches/a/root.loro").is_some());
        assert!(read("branches/b/root.loro").is_none(), "folder {folder}");
        assert!(has(&Project::open(&path).unwrap(), "/B"));
    }
}

fn manifest(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&entry(path, "project.json").unwrap()).unwrap()
}

/// BAE 0.1.1 opens a `.baez` and would drop the versions in it when it saves:
/// a file that has some says that it needs a newer one. Any other file, and
/// one whose versions are all gone, does not.
#[test]
fn a_file_with_versions_in_it_asks_older_versions_to_update() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.baez");
    let mut p = project(&path, "/A");
    assert_eq!(manifest(&path)["version"], 1);
    let empty = side(&LoroDoc::new(), &[]);
    let contents = p.contents().with_side_docs(empty);
    p.saved(&contents.write(&path, WriteJob::default()).unwrap());
    assert_eq!(manifest(&path)["version"], 1);

    let (index, branch) = (LoroDoc::new(), LoroDoc::new());
    note(&index, "a version");
    note(&branch, "a");
    write_side_docs(&path, &side(&index, &[("a", &branch)])).unwrap();
    assert_eq!(manifest(&path)["version"], 2);
    // Saved by somebody who does not know them.
    let mut p = Project::open(&path).unwrap();
    make(&mut p, "root", "/B");
    p.save().unwrap();
    assert_eq!(manifest(&path)["version"], 2);
    assert!(entry(&path, "branches/a/root.loro").is_some());
    // A `.bae` folder stays one every version reads.
    let folder = tmp.path().join("Old.bae");
    p.save_as_folder(&folder).unwrap();
    let json = fs::read(folder.join("project.json")).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json["version"], 1);
}

/// Two people name a version at the same time: both are in the file, and the
/// branch only one of them has.
#[test]
fn versions_of_two_people_are_all_in_the_file() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    project(&path, "/A");
    let (alice, bob, branch) = (LoroDoc::new(), LoroDoc::new(), LoroDoc::new());
    note(&alice, "Alice's");
    note(&bob, "Bob's");
    note(&branch, "a");
    write_side_docs(&path, &side(&alice, &[("a", &branch)])).unwrap();
    write_side_docs(&path, &side(&bob, &[])).unwrap();
    let there = LoroDoc::new();
    there
        .import(&entry(&path, "history.loro").unwrap())
        .unwrap();
    let text = there.get_text("t").to_string();
    assert!(text.contains("Alice's") && text.contains("Bob's"), "{text}");
    assert!(entry(&path, "branches/a/root.loro").is_some());
}

/// A link to a project is that project: it is saved, and edited together, with
/// whoever opened the file itself.
#[cfg(unix)]
#[test]
fn a_link_to_a_project_saves_the_project() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let (nas, desktop) = (tmp.path().join("nas"), tmp.path().join("desktop"));
    fs::create_dir_all(&nas).unwrap();
    fs::create_dir_all(&desktop).unwrap();
    let path = nas.join("Film.bae");
    project(&path, "/A");
    let link = desktop.join("Film.bae");
    std::os::unix::fs::symlink("../nas/Film.bae", &link).unwrap();
    let mut p = Project::open(&link).unwrap();
    assert_eq!(file_id(p.location().unwrap()), file_id(&path));
    assert_eq!(
        team_folder(p.location().unwrap()).canonicalize().ok(),
        team_folder(&path).canonicalize().ok()
    );
    make(&mut p, "root", "/B");
    p.save().unwrap();
    // Save As over a link, too.
    let mut other = Project::new();
    make(&mut other, "root", "/C");
    let second = desktop.join("Other.bae");
    std::os::unix::fs::symlink(&path, &second).unwrap();
    assert!(has(&Project::open(&path).unwrap(), "/B"));
    other.save_as(&second).unwrap();
    for link in [&link, &second] {
        assert!(fs::symlink_metadata(link).unwrap().is_symlink());
    }
    assert!(has(&Project::open(&path).unwrap(), "/C"));
    assert_eq!(names(&nas), ["Film.bae"]);
    assert_eq!(names(&desktop), ["Film.bae", "Other.bae"]);
}

/// A damaged file may say that something in it is as large as anything: it
/// fails to open, and takes no memory for that.
#[test]
fn a_damaged_size_does_not_end_the_program() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    project(&path, "/A");
    let mut bytes = fs::read(&path).unwrap();
    // The uncompressed size of each entry in the directory (`PK\x01\x02`).
    let at: Vec<usize> = (0..bytes.len() - 4)
        .filter(|i| bytes[*i..].starts_with(b"PK\x01\x02"))
        .collect();
    assert!(!at.is_empty());
    for i in at {
        bytes[i + 24..i + 28].copy_from_slice(&0xFFFF_FFF0_u32.to_le_bytes());
    }
    fs::write(&path, bytes).unwrap();
    // (Whether it can be read all the same is up to the zip reader.)
    let _ = Project::open(&path);
}

/// A `.bae` folder becomes a file in its place, with its footage; the edits
/// people keep in its `updates/` are in the file's team folder.
#[test]
fn a_folder_becomes_one_file() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    p.save_as_folder(&path).unwrap();
    for (name, bytes) in [
        ("assets/a/clip.mov", &b"footage"[..]),
        ("updates/root/felix.log", b"log"),
        ("desktop.ini", b"windows"),
    ] {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    // Something of the user's in it: it stays a folder.
    fs::write(path.join("notes.txt"), b"mine").unwrap();
    let mut p = Project::open(&path).unwrap();
    make(&mut p, "root", "/B");
    assert!(
        p.contents()
            .upgrade_folder(WriteJob::default())
            .unwrap()
            .is_none()
    );
    assert!(path.is_dir());
    fs::remove_file(path.join("notes.txt")).unwrap();

    let saved = p
        .contents()
        .upgrade_folder(WriteJob::default())
        .unwrap()
        .expect("a file");
    p.saved(&saved);
    assert!(path.is_file());
    assert_eq!(
        entry(&path, "assets/a/clip.mov").as_deref(),
        Some(&b"footage"[..])
    );
    let team = team_folder(&path);
    assert_eq!(team, tmp.path().join(".Film.bae-team"));
    assert_eq!(
        fs::read(team.join("updates/root/felix.log")).unwrap(),
        b"log"
    );
    let opened = Project::open(&path).unwrap();
    assert!(has(&opened, "/A") && has(&opened, "/B"));
    make(&mut p, "root", "/C");
    p.save().unwrap();
    assert!(has(&Project::open(&path).unwrap(), "/C"));
    assert_eq!(
        entry(&path, "assets/a/clip.mov").as_deref(),
        Some(&b"footage"[..])
    );
}

/// The process ended while the folder was at its team folder's name and the
/// file not yet in its place: opening it puts it back.
#[test]
fn an_upgrade_cut_short_opens_as_the_folder_it_was() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    p.save_as_folder(&path).unwrap();
    fs::rename(&path, team_folder(&path)).unwrap();
    assert!(has(&Project::open(&path).unwrap(), "/A"));
    assert!(path.is_dir());
}

/// Files copied in report how far they are and stop when asked; the file
/// that was there stays.
#[test]
fn copying_footage_in_reports_and_can_be_stopped() {
    saves();
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let tmp = tempfile::tempdir().unwrap();
    let clip: PathBuf = tmp.path().join("clip.mov");
    fs::write(&clip, vec![7u8; 3 << 20]).unwrap();
    let path = tmp.path().join("Film.baez");
    let mut p = project(&path, "/A");
    make(&mut p, "root", "/B");
    let assets = vec![BaezAsset {
        name: "assets/clip.mov".into(),
        source: clip,
    }];
    let (seen, stop) = (AtomicU64::new(0), AtomicBool::new(false));
    let progress = |done: u64, total: u64, name: &str| {
        assert_eq!((total, name), (3 << 20, "assets/clip.mov"));
        seen.fetch_max(done, Ordering::Relaxed);
        stop.store(done > 0, Ordering::Relaxed);
    };
    let job = WriteJob {
        progress: Some(&progress),
        cancel: Some(&stop),
    };
    let contents = p.contents().embed(assets);
    assert!(matches!(
        contents.write(&path, job),
        Err(ProjectError::Cancelled)
    ));
    assert!(seen.load(Ordering::Relaxed) > 0);
    assert!(!has(&Project::open(&path).unwrap(), "/B"));
    assert_eq!(names(tmp.path()), ["Film.baez", "clip.mov"]);
    contents.write(&path, WriteJob::default()).unwrap();
    assert!(has(&Project::open(&path).unwrap(), "/B"));
    assert_eq!(entry(&path, "assets/clip.mov").unwrap().len(), 3 << 20);
}

/// A document of many megabytes is written with what someone else saved
/// meanwhile.
#[test]
fn a_large_document_keeps_what_someone_else_saved() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut alice = Project::new();
    make(&mut alice, "root", "/A");
    let mut x = 7u32;
    let baked: String = (0..18 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            char::from(b'0' + (x % 75) as u8)
        })
        .collect();
    let set = |p: &mut Project, attr: &str, value: &str| {
        let value =
            json!({"path": "/A", "attr": attr, "value": {"type": "string", "value": value}});
        CommandRegistry::with_builtins()
            .execute(
                &mut p.stage,
                &AuthorId::new("user:a").unwrap(),
                "attr.set",
                value,
            )
            .unwrap();
    };
    set(&mut alice, "baked", &baked);
    alice.save_as(&path).unwrap();
    let mut bob = Project::open(&path).unwrap();
    set(&mut alice, "note", "Alice's");
    alice.save().unwrap();
    make(&mut bob, "root", "/Bob");
    let saved = bob.contents().write(&path, WriteJob::default()).unwrap();
    // The file has Alice's note too, and so has Bob's project now.
    bob.saved(&saved);
    let root = bob.stage.sublayer(&id("root")).unwrap();
    assert_eq!(saved.version(&id("root")), Some(&root.version()));
    let opened = Project::open(&path).unwrap();
    assert!(has(&opened, "/Bob"));
    let a = opened.stage.prim(&PrimPath::new("/A").unwrap()).unwrap();
    assert_eq!(a.value("note").and_then(|v| v.as_str()), Some("Alice's"));
    assert_eq!(a.value("baked").and_then(|v| v.as_str()), Some(&*baked));
}

/// Two people who only meet in the file (`bae mcp`, an app whose link is
/// down) and save again and again: what one saved is in the other's project
/// after the other's next save, so none of the later saves takes it out.
#[test]
fn saving_again_keeps_what_someone_else_saved() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    project(&path, "/A");
    let mut agent = Project::open(&path).unwrap();
    let mut user = Project::open(&path).unwrap();
    make(&mut user, "root", "/User");
    user.stage.create_sublayer(id("fx"), 0).unwrap();
    make(&mut user, "fx", "/UserFx");
    user.save().unwrap();
    drop(user);
    for i in 0..4 {
        make(&mut agent, "root", &format!("/Agent{i}"));
        agent.save().unwrap();
        let opened = Project::open(&path).unwrap();
        for comp in ["/User", "/UserFx", &format!("/Agent{i}")] {
            assert!(has(&opened, comp), "{comp} after save {i}");
        }
        assert_eq!(opened.stage.layer_stack(), [id("fx"), id("root")]);
    }
    assert!(has(&agent, "/User") && has(&agent, "/UserFx"));

    // In turns, both editing the same sublayers.
    let mut user = Project::open(&path).unwrap();
    for i in 0..3 {
        make(&mut user, "fx", &format!("/U{i}"));
        user.save().unwrap();
        user.save().unwrap();
        make(&mut agent, "fx", &format!("/G{i}"));
        agent.save().unwrap();
        agent.save().unwrap();
    }
    let opened = Project::open(&path).unwrap();
    for i in 0..3 {
        for comp in [format!("/U{i}"), format!("/G{i}")] {
            assert!(has(&opened, &comp), "{comp}");
        }
    }
    assert!(has(&opened, "/User"));
}

/// Removes the project's ID, as a `.baez` of an earlier version has none.
fn without_id(path: &Path) {
    let bytes = fs::read(path).unwrap();
    let mut zip = zip::ZipWriter::new_append(
        fs::File::options()
            .read(true)
            .write(true)
            .open(path)
            .unwrap(),
    )
    .unwrap();
    zip.set_raw_comment(Box::default()).unwrap();
    zip.finish().unwrap();
    assert!(bytes.len() > 100);
    assert_eq!(file_id(path), None);
}

/// A file of an earlier version has no ID: the first save gives it one, and
/// the others who have it open keep saving into the same project. So does
/// whoever still had it open as a folder when somebody made it a file.
#[test]
fn a_project_keeps_the_id_somebody_gave_it() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Old.baez");
    project(&path, "/A");
    without_id(&path);
    let mut alice = Project::open(&path).unwrap();
    let mut bob = Project::open(&path).unwrap();
    make(&mut alice, "root", "/Alice");
    alice.save().unwrap();
    let given = file_id(&path).expect("an ID");
    make(&mut bob, "root", "/Bob");
    bob.save().unwrap();
    assert_eq!(file_id(&path), Some(given.clone()));
    make(&mut alice, "root", "/Alice2");
    alice.save().unwrap();
    assert_eq!(file_id(&path), Some(given));
    let opened = Project::open(&path).unwrap();
    for comp in ["/Alice", "/Alice2", "/Bob"] {
        assert!(has(&opened, comp), "{comp}");
    }

    let path = tmp.path().join("Film.bae");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    p.save_as_folder(&path).unwrap();
    let mut late = Project::open(&path).unwrap();
    let saved = p.contents().upgrade_folder(WriteJob::default()).unwrap();
    p.saved(&saved.expect("a file"));
    let given = file_id(&path).expect("an ID");
    make(&mut late, "root", "/Late");
    late.save().unwrap();
    assert_eq!(file_id(&path), Some(given));
    make(&mut p, "root", "/B");
    p.save().unwrap();
    let opened = Project::open(&path).unwrap();
    assert!(has(&opened, "/Late") && has(&opened, "/B"));

    // Without an ID to tell, another project is known by its edits.
    let mut old = Project::open(&path).unwrap();
    let other = tmp.path().join("Other.bae");
    project(&other, "/Other");
    without_id(&other);
    fs::rename(&other, &path).unwrap();
    make(&mut old, "root", "/Old");
    assert!(matches!(old.save(), Err(ProjectError::OtherProject(_))));
    assert!(has(&Project::open(&path).unwrap(), "/Other"));
}

/// The folder a project was goes only when all of its footage is in the
/// file: what cannot be read fails the upgrade, whatever it is called.
#[test]
fn an_upgrade_takes_all_of_the_footage_or_none() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    p.save_as_folder(&path).unwrap();
    let put = |name: &str| {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, name).unwrap();
    };
    put("assets/plate.tmp-v2.mov");
    put("assets/deep/er/b.mov");
    put("assets/.DS_Store");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let deep = path.join("assets/deep");
        fs::set_permissions(&deep, fs::Permissions::from_mode(0o000)).unwrap();
        // (Root may read it all the same.)
        if fs::read_dir(&deep).is_err() {
            let failed = p.contents().upgrade_folder(WriteJob::default());
            assert!(matches!(failed, Err(ProjectError::Io { .. })), "{failed:?}");
            assert!(path.is_dir());
            assert_eq!(names(tmp.path()), ["Film.bae"]);
        }
        fs::set_permissions(&deep, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let upgrade = p.contents().begin_upgrade(WriteJob::default()).unwrap();
    assert!(path.is_dir(), "still the folder while it is written");
    p.saved(&upgrade.expect("written").finish().unwrap().expect("a file"));
    assert_eq!(
        entry(&path, "assets/plate.tmp-v2.mov").as_deref(),
        Some(&b"assets/plate.tmp-v2.mov"[..])
    );
    let team = team_folder(&path);
    assert_eq!(files_not_in(&team, &path).unwrap(), [""; 0]);
    fs::write(team.join("assets/deep/late.mov"), "late").unwrap();
    fs::write(team.join("assets/deep/er/b.mov"), "longer than before").unwrap();
    assert_eq!(
        files_not_in(&team, &path).unwrap(),
        ["assets/deep/er/b.mov", "assets/deep/late.mov"]
    );
}

/// Somebody saved into the folder while it was written as a file: it stays a
/// folder, with what they saved.
#[test]
fn a_folder_saved_into_meanwhile_stays_a_folder() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    p.save_as_folder(&path).unwrap();
    let mut other = Project::open(&path).unwrap();
    make(&mut p, "root", "/B");
    let upgrade = p.contents().begin_upgrade(WriteJob::default()).unwrap();
    make(&mut other, "root", "/Other");
    other.save().unwrap();
    assert!(upgrade.expect("written").finish().unwrap().is_none());
    assert!(has(&Project::open(&path).unwrap(), "/Other"));
    assert_eq!(names(tmp.path()), ["Film.bae"]);
}

/// The file was moved away while the project was open: with footage in it a
/// save fails instead of writing one without; without footage it is written
/// again, as in After Effects.
#[test]
fn a_save_without_the_file_it_takes_footage_from_fails() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let clip = tmp.path().join("clip.mov");
    fs::write(&clip, b"footage").unwrap();
    let path = tmp.path().join("Film.baez");
    let mut p = Project::new();
    make(&mut p, "root", "/A");
    let clip = BaezAsset {
        name: "assets/clip.mov".into(),
        source: clip,
    };
    p.write_baez(&path, &[clip]).unwrap();
    let mut p = Project::open(&path).unwrap();
    // (In the same folder it would be found.)
    let elsewhere = tempfile::tempdir().unwrap();
    let away = elsewhere.path().join("Away.baez");
    fs::rename(&path, &away).unwrap();
    make(&mut p, "root", "/B");
    assert!(matches!(p.save(), Err(ProjectError::FilesGone(f)) if f == path));
    // Somewhere else the edits can be saved, and it says what is not there.
    let saved = p
        .contents()
        .write(&tmp.path().join("Copy.baez"), WriteJob::default())
        .unwrap();
    assert!(saved.lost_files);
    p.moved_to(&away);
    p.save().unwrap();
    assert!(has(&Project::open(&away).unwrap(), "/B"));
    assert_eq!(
        entry(&away, "assets/clip.mov").as_deref(),
        Some(&b"footage"[..])
    );

    let bae = tmp.path().join("Plain.bae");
    let mut p = project(&bae, "/A");
    fs::rename(&bae, elsewhere.path().join("Moved.bae")).unwrap();
    p.save().unwrap();
    assert!(has(&Project::open(&bae).unwrap(), "/A"));
}

/// Temporary files of saves that were cut off go with the next save, once
/// they are a day old; one being written stays.
#[test]
fn what_a_save_that_was_cut_off_left_is_removed() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut p = project(&path, "/A");
    let left = |name: &str, days: u64| {
        let file = tmp.path().join(name);
        fs::write(&file, b"half a project").unwrap();
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86400);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(at)
            .unwrap();
    };
    left(".Film.bae.tmp-1-2-3", 2);
    left(".Film.bae.tmp-4-5-6", 0);
    left(".Film 2.bae.tmp-1-2-3", 2);
    left(".bae.tmp-0123456789abcdef", 2);
    left(".bae.tmp-1123456789abcdef", 0);
    p.save().unwrap();
    assert_eq!(
        names(tmp.path()),
        [
            ".Film 2.bae.tmp-1-2-3",
            ".Film.bae.tmp-4-5-6",
            ".bae.tmp-1123456789abcdef",
            "Film.bae"
        ]
    );
}

/// The file renamed in the Finder, then Save before anything noticed: into the
/// renamed file, which the project goes on with. A copy of it is not it.
#[test]
fn a_save_goes_into_the_renamed_file() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    let mut p = project(&path, "/A");
    let film = tmp.path().join("Film 2.bae");
    fs::rename(&path, &film).unwrap();
    make(&mut p, "root", "/B");
    p.save().unwrap();
    assert_eq!(p.location(), Some(film.as_path()));
    assert_eq!(names(tmp.path()), ["Film 2.bae"]);
    assert!(has(&Project::open(&film).unwrap(), "/B"));

    // A copy beside it: still the renamed one.
    fs::copy(&film, tmp.path().join("Copy.bae")).unwrap();
    let last = tmp.path().join("Film 3.bae");
    fs::rename(&film, &last).unwrap();
    make(&mut p, "root", "/C");
    let saved = p.contents().write(&film, WriteJob::default()).unwrap();
    p.saved(&saved);
    if cfg!(unix) {
        assert!(!saved.made_again);
        assert_eq!(p.location(), Some(last.as_path()));
        assert_eq!(names(tmp.path()), ["Copy.bae", "Film 3.bae"]);
    }
    assert!(!has(
        &Project::open(tmp.path().join("Copy.bae")).unwrap(),
        "/C"
    ));
}

/// The file was moved to another folder: Save makes a new one in its place,
/// and says so. The moved one stays as it was.
#[test]
fn a_save_without_its_file_says_that_it_made_it_again() {
    saves();
    let (tmp, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = tmp.path().join("Film.bae");
    let mut p = project(&path, "/A");
    let moved = elsewhere.path().join("Film.bae");
    fs::rename(&path, &moved).unwrap();
    make(&mut p, "root", "/B");
    let saved = p.contents().write(&path, WriteJob::default()).unwrap();
    p.saved(&saved);
    assert!(saved.made_again);
    assert!(has(&Project::open(&path).unwrap(), "/B"));
    assert!(!has(&Project::open(&moved).unwrap(), "/B"));
    let again = p.contents().write(&path, WriteJob::default()).unwrap();
    assert!(!again.made_again);
}

/// A name as long as they get (80 Chinese characters are 240 bytes, and 255
/// are taken): saved, and the team folder's name stays short enough for a
/// share that takes 143, on every computer the same.
#[test]
fn a_long_name_can_be_saved() {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let name = "长".repeat(80);
    let path = tmp.path().join(format!("{name}.bae"));
    let mut p = project(&path, "/A");
    make(&mut p, "root", "/B");
    p.save().unwrap();
    assert_eq!(names(tmp.path()), [format!("{name}.bae")]);
    let team = |name: &str| team_folder(Path::new(name)).to_string_lossy().into_owned();
    let long = team(&format!("{name}.bae"));
    assert!(
        long.starts_with(".长长") && long.ends_with("-team"),
        "{long}"
    );
    assert!(long.len() + ".done-01234567".len() <= 143, "{}", long.len());
    assert_ne!(long, team(&format!("{name}2.bae")));
    assert_eq!(team(&"é".repeat(80)), team(&"e\u{301}".repeat(80)));
    assert_eq!(team("Film.bae"), ".Film.bae-team");
}

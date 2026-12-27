//! The files that documents were opened from, where a project is saved, copied and shared.

use std::path::{Path, PathBuf};

use bae_blocks::{NoOriginal, ORIGINALS, Originals, originals_in};
use bae_model::project::WriteJob;
use bae_model::{AuthorId, ModelError, Op, PrimPath, PrimType, Project, Stage, Value};

struct Desk {
    folder: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        Desk {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Another computer with the same project.
    fn computer(&self, name: &str, project: Option<&Path>) -> Originals {
        Originals::new(&self.at(name), project)
    }
}

fn run(stage: &mut Stage, ops: Vec<Op>) {
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
    };
    let me = AuthorId::new("user:me").unwrap();
    stage.transact::<_, ModelError>(&me, "edit", all).unwrap();
}

/// A drawing with an object that is from the file `of`.
fn opened(of: &str) -> Project {
    let mut project = Project::new();
    let paths = ["/d", "/d/a"].map(|p| PrimPath::new(p).unwrap());
    let kinds = [PrimType::DRAWING, PrimType::ART_PATH];
    let mut ops: Vec<Op> = paths
        .iter()
        .zip(kinds)
        .map(|(path, kind)| Op::CreatePrim {
            path: path.clone(),
            specifier: Default::default(),
            prim_type: Some(kind),
            index: None,
        })
        .collect();
    ops.push(Op::SetValue {
        path: paths[1].clone(),
        attr: "ai:of".into(),
        value: Some(Value::String(format!("{of}:7"))),
    });
    run(&mut project.stage, ops);
    project
}

/// As the app saves: what the documents say they are from goes along.
fn save(project: &Project, originals: &Originals, file: &Path, tidy: bool) -> Vec<String> {
    let needed = originals_in(&project.stage, false);
    let save = originals.for_save(&needed, tidy).unwrap();
    let contents = project.contents().also(save.embed, save.forget);
    contents.write(file, WriteJob::default()).unwrap();
    originals.saved(Some(file));
    save.missing
}

fn entries(file: &Path) -> Vec<String> {
    let zip = std::fs::File::open(file).unwrap();
    let zip = bae_model::project::project_zip(&zip, file).unwrap();
    let names = zip.file_names().map(|n| n.unwrap().into_owned());
    let mut names: Vec<String> = names.filter(|n| n.starts_with(ORIGINALS)).collect();
    names.sort();
    names
}

#[test]
fn an_original_goes_with_the_project() {
    let desk = Desk::new();
    let file = desk.at("work.bae");
    let here = desk.computer("here", None);
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let name = here.put("abc123", "ai", &bytes).unwrap();
    assert_eq!(name, "abc123.ai");
    assert_eq!(here.read(&name, 10..14).unwrap(), bytes[10..14]);
    let mut project = opened("abc123");
    assert!(save(&project, &here, &file, true).is_empty());
    assert_eq!(entries(&file), [format!("{ORIGINALS}abc123.ai")]);
    // Another save takes nothing more.
    let again = here.for_save(std::slice::from_ref(&name), true).unwrap();
    assert!(again.embed.is_empty() && again.forget.is_empty());
    // On another computer it is read from the project, a part of it alone.
    let there = desk.computer("there", Some(&file));
    assert_eq!(there.len(&name).unwrap(), 300_000);
    let end = there.read(&name, 299_990..400_000).unwrap();
    assert_eq!(end, bytes[299_990..]);
    let made = desk.at("there.originals");
    assert!(!made.exists(), "nothing is made for that");
    assert!(matches!(there.read_all("nobody.ai"), Err(NoOriginal::Gone)));
    // Nobody is from it any more: the next save leaves it out; undone, it is there again.
    let gone = Op::DeletePrim {
        path: PrimPath::new("/d/a").unwrap(),
    };
    run(&mut project.stage, vec![gone]);
    assert!(originals_in(&project.stage, false).is_empty());
    let undone = originals_in(&project.stage, true);
    assert_eq!(undone, std::slice::from_ref(&name));
    save(&project, &there, &file, true);
    assert!(entries(&file).is_empty());
    let me = AuthorId::new("user:me").unwrap();
    project.stage.undo(&me).unwrap();
    assert!(save(&project, &there, &file, true).is_empty());
    assert_eq!(there.read_all(&name).unwrap(), bytes);
    assert_eq!(entries(&file).len(), 1);
}

#[test]
fn a_file_is_copied_as_it_is_and_can_be_stopped() {
    let desk = Desk::new();
    let here = desk.computer("here", None);
    let from = desk.at("large.psd");
    let bytes: Vec<u8> = (0..5_000_000u32).map(|i| (i / 7) as u8).collect();
    std::fs::write(&from, &bytes).unwrap();
    let kept = || std::fs::read_dir(desk.at("here.originals")).map_or(0, Iterator::count);
    let stopped = here.put_file(&from, "psd", &mut |done, _| done < 2_000_000);
    assert_eq!(stopped.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(kept(), 0, "nothing is left behind");
    let mut went = Vec::new();
    let name = here
        .put_file(&from, "psd", &mut |done, all| {
            went.push((done, all));
            true
        })
        .unwrap();
    assert_eq!(went.first(), Some(&(0, 5_000_000)));
    assert_eq!(went.last(), Some(&(5_000_000, 5_000_000)));
    assert_eq!(here.read_all(&name).unwrap(), bytes);
    // The same one again is there once.
    let again = here.put_file(&from, "psd", &mut |_, _| true).unwrap();
    assert_eq!((again, kept()), (name, 1));
    // A name is no way out of the folder.
    assert!(here.put("../x", "ai", b"").is_err());
}

#[test]
fn what_others_opened_comes_from_the_team_folder() {
    let desk = Desk::new();
    let file = desk.at("work.bae");
    let project = opened("fff");
    let (one, two) = (
        desk.computer("one", Some(&file)),
        desk.computer("two", Some(&file)),
    );
    save(&Project::new(), &one, &file, true);
    let team = desk.at(".work-team");
    let name = one.put("fff", "ai", b"of the first").unwrap();
    two.look_in(&team);
    two.others(true);
    // It is on its way as long as somebody else is there.
    assert!(matches!(two.read_all(&name), Err(NoOriginal::NotYet)));
    let needed = originals_in(&project.stage, false);
    one.send(&needed).unwrap();
    assert!(!team.exists(), "not shared yet");
    one.look_in(&team);
    one.others(true);
    one.send(&needed).unwrap();
    assert_eq!(two.read_all(&name).unwrap(), b"of the first");
    // Whoever saves has it in the file, and then it is not sent again.
    assert!(save(&project, &two, &file, false).is_empty());
    assert_eq!(entries(&file).len(), 1);
    std::fs::remove_dir_all(&team).unwrap();
    two.send(&needed).unwrap();
    assert!(!team.exists());
    assert_eq!(two.read_all(&name).unwrap(), b"of the first");
    // Alone, and nowhere: that is said, and the project is saved without it.
    let three = desk.computer("three", None);
    let lone = desk.at("lone.bae");
    assert_eq!(save(&project, &three, &lone, false), [name]);
}

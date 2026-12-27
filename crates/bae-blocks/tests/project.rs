//! Projects whose layers have blocks: saved while somebody paints, and painted by two.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bae_blocks::{Blocks, Record, in_event, in_history, needed, places_of};
use bae_model::project::Saved;
use bae_model::tiles::Content;
use bae_model::{
    AuthorId, ModelError, Op, PrimPath, PrimType, Project, ProjectContents, ProjectError, Stage,
    TileFormat, Tiles, Value, WriteJob,
};

const FORMAT: TileFormat = TileFormat {
    side: 32,
    channels: 4,
    bytes: 1,
};

fn layer() -> PrimPath {
    PrimPath::new("/photo/layer").unwrap()
}

fn record(n: u32) -> Record {
    let pixels = (0..32 * 32).flat_map(|i: u32| (n ^ (i / 64)).to_le_bytes());
    Record::new(FORMAT, pixels.collect()).unwrap()
}

fn run(stage: &mut Stage, ops: Vec<Op>) {
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
    };
    let me = AuthorId::new("user:me").unwrap();
    stage.transact::<_, ModelError>(&me, "edit", all).unwrap();
}

fn start() -> Project {
    let mut project = Project::new();
    let create = |path: &PrimPath, prim_type| Op::CreatePrim {
        path: path.clone(),
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let photo = layer().parent().unwrap();
    let ops = vec![
        create(&photo, PrimType::PHOTO),
        create(&layer(), PrimType::PHOTO_LAYER),
    ];
    run(&mut project.stage, ops);
    project
}

fn tiles(stage: &Stage) -> Tiles {
    match stage.prim(&layer()).unwrap().value("pixels") {
        Some(Value::Tiles(t)) => (**t).clone(),
        _ => Tiles::new(FORMAT),
    }
}

/// The blocks first, then the document that says where they are.
fn paint(stage: &mut Stage, blocks: &Blocks, places: impl Iterator<Item = ([i32; 2], u32)>) {
    let mut to = tiles(stage);
    let new: Vec<_> = places
        .map(|(at, n)| (at, Content::Block(blocks.put(record(n)))))
        .collect();
    to.put(new);
    let set = Op::SetValue {
        path: layer(),
        attr: "pixels".into(),
        value: Some(Value::Tiles(Arc::new(to))),
    };
    run(stage, vec![set]);
}

/// As the app saves a project with blocks: as it is at one moment.
fn write(contents: ProjectContents, blocks: &Blocks, file: &Path) -> Saved {
    let mut names = Vec::new();
    let contents = contents.edited(|stage| {
        names = needed(stage);
        Ok::<_, ProjectError>(())
    });
    let save = blocks.for_save(names, true).unwrap();
    assert_eq!(save.missing, []);
    let contents = contents.unwrap().also(save.embed, save.forget);
    contents.write(file, WriteJob::default()).unwrap()
}

/// What is saved while somebody goes on painting has every block that it says is there.
#[test]
fn a_project_saved_while_somebody_paints_has_all_its_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let mut project = start();
    let file = dir.path().join("a.bae");
    let mut n = 0;
    let mut stroke = |project: &mut Project| {
        let at = |i: u32| ([(n + i) as i32 % 23, (n / 5) as i32 % 9], n * 10 + i);
        paint(&mut project.stage, &blocks, (0..4).map(at));
        n += 1;
    };
    for round in 0..12 {
        stroke(&mut project);
        let contents = project.contents();
        let done = AtomicBool::new(false);
        let saved = std::thread::scope(|scope| {
            let save = scope.spawn(|| {
                let saved = write(contents, &blocks, &file);
                done.store(true, Ordering::Release);
                saved
            });
            while !done.load(Ordering::Acquire) {
                stroke(&mut project);
            }
            save.join().unwrap()
        });
        project.saved(&saved);
        blocks.saved(Some(&file));
        // On a computer that never saw any of it.
        let there = Project::open(&file).unwrap();
        let other = Blocks::new(&dir.path().join("other"), Some(&file));
        let names = needed(&there.stage);
        assert!(names.len() > round);
        for name in names {
            other.read(name).unwrap();
        }
    }
    assert!(n > 24, "{n}");
}

/// The project's own package, with everything it needs, in another folder.
#[test]
fn a_package_has_its_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let mut project = start();
    paint(
        &mut project.stage,
        &blocks,
        (0..30).map(|n| ([n as i32, 0], n)),
    );
    let file = dir.path().join("a.baez");
    write(project.contents(), &blocks, &file);
    let other = dir.path().join("elsewhere");
    std::fs::create_dir(&other).unwrap();
    let moved = other.join("b.baez");
    std::fs::rename(&file, &moved).unwrap();
    let there = Project::open(&moved).unwrap();
    let blocks = Blocks::new(&dir.path().join("two"), Some(&moved));
    let all = tiles(&there.stage);
    for (n, place) in all.places().enumerate() {
        let Content::Block(name) = place[0].content else {
            panic!("{place:?}");
        };
        assert!(*blocks.read(name).unwrap() == record(n as u32));
    }
    assert_eq!(all.len(), 30);
    // Painted on there, and saved: what was there stays in it.
    let mut there = there;
    paint(&mut there.stage, &blocks, [([3, 0], 99)].into_iter());
    let saved = write(there.contents(), &blocks, &moved);
    there.saved(&saved);
    let last = Blocks::new(&dir.path().join("three"), Some(&moved));
    for name in needed(&Project::open(&moved).unwrap().stage) {
        last.read(name).unwrap();
    }
}

/// A tile whose block was not to be had is not taken for good, or for empty.
#[test]
fn where_a_missing_block_is_can_be_told() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let mut project = start();
    paint(
        &mut project.stage,
        &blocks,
        (0..4).map(|n| ([n as i32, 7], n)),
    );
    // Somebody else's, which did not come.
    let elsewhere = Blocks::new(&dir.path().join("elsewhere"), None);
    paint(&mut project.stage, &elsewhere, [([9, 8], 50)].into_iter());
    let save = blocks.for_save(needed(&project.stage), true).unwrap();
    assert_eq!(save.missing, [record(50).name()]);
    let at = places_of(&project.stage, &save.missing);
    assert_eq!(at, [(layer(), "pixels".into(), [9, 8])]);
    assert_eq!(places_of(&project.stage, &[]), []);
    let file = dir.path().join("a.bae");
    let contents = project.contents().also(save.embed, save.forget);
    contents.write(&file, WriteJob::default()).unwrap();
    // Opened: it is known that it is missing, and where.
    let there = Project::open(&file).unwrap();
    let other = Blocks::new(&dir.path().join("other"), Some(&file));
    let absent = other.absent(needed(&there.stage));
    assert_eq!(places_of(&there.stage, &absent), at);
}

/// What was painted over is needed as long as an undo or a redo leads to it.
#[test]
fn the_history_needs_what_was_painted_over() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let mut project = start();
    let me = AuthorId::new("user:me").unwrap();
    let name = |n| record(n).name();
    let one =
        |project: &mut Project, n| paint(&mut project.stage, &blocks, [([0, 0], n)].into_iter());
    for n in 0..3 {
        one(&mut project, n);
    }
    let old = in_history(&project.stage);
    assert!(old.contains(&name(0)) && old.contains(&name(1)));
    assert_eq!(needed(&project.stage), [name(2)]);
    let event = project.stage.undo(&me).unwrap();
    assert_eq!(in_event(&project.stage, &event), [name(1)]);
    assert!(in_history(&project.stage).contains(&name(2)));
    // A deleted layer comes back with all of it.
    let delete = Op::DeletePrim { path: layer() };
    run(&mut project.stage, vec![delete]);
    assert_eq!(needed(&project.stage), []);
    assert!(in_history(&project.stage).contains(&name(1)));
    let event = project.stage.undo(&me).unwrap();
    assert_eq!(in_event(&project.stage, &event), [name(1)]);
    // Two steps are kept: what is older is nobody's.
    project.stage.set_undo_limit(2);
    for n in 10..14 {
        one(&mut project, n);
    }
    let old = in_history(&project.stage);
    assert!(
        !old.contains(&name(1)) && old.contains(&name(12)),
        "{old:?}"
    );
}

#[test]
fn a_project_without_photo_documents_needs_none() {
    assert_eq!(needed(&Stage::new()), []);
    let mut project = start();
    assert_eq!(needed(&project.stage), []);
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    paint(
        &mut project.stage,
        &blocks,
        (0..2).map(|n| ([n as i32, 0], n)),
    );
    // Under a stroke of somebody else, and one that was undone: only what is still said.
    project
        .stage
        .undo(&AuthorId::new("user:me").unwrap())
        .unwrap();
    assert_eq!(needed(&project.stage), []);
}

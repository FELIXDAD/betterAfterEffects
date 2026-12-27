//! Projects with photo documents, as the app opens, saves, copies, shares and closes them.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, Record, needed};
use bae_model::project::team_folder;
use bae_model::tiles::Content;
use bae_model::{BlockName, ModelError, Op, PrimPath, PrimType, Project, TileFormat, Tiles, Value};
use bae_sync::ClientId;

use super::super::{Document, SharingNotice};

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

/// On a computer of its own: `cache` is its folder for blocks.
fn document(cache: &Path) -> Document {
    let mut doc = Document::new(None);
    doc.set_blocks_folder(cache.to_owned());
    doc
}

fn opened(cache: &Path, path: &Path) -> Document {
    let mut doc = document(cache);
    doc.open(path).unwrap();
    doc
}

fn run(doc: &mut Document, ops: Vec<Op>) {
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
    };
    let author = doc.author.clone();
    let stage = &mut doc.project.stage;
    stage
        .transact::<_, ModelError>(&author, "edit", all)
        .unwrap();
    doc.say_blocks();
}

fn with_photo(doc: &mut Document) {
    let create = |path: PrimPath, prim_type| Op::CreatePrim {
        path,
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let photo = layer().parent().unwrap();
    let make = vec![
        create(photo, PrimType::PHOTO),
        create(layer(), PrimType::PHOTO_LAYER),
    ];
    run(doc, make);
}

fn tiles(doc: &Document) -> Tiles {
    match doc.project.stage.prim(&layer()).unwrap().value("pixels") {
        Some(Value::Tiles(t)) => (**t).clone(),
        _ => Tiles::new(FORMAT),
    }
}

fn paint(doc: &mut Document, places: std::ops::Range<i32>, n: u32) {
    let mut tiles = tiles(doc);
    let new: Vec<_> = places
        .map(|x| {
            let block = doc.pixels.blocks.put(record(n + x as u32));
            ([x, 0], Content::Block(block))
        })
        .collect();
    tiles.put(new);
    let set = Op::SetValue {
        path: layer(),
        attr: "pixels".into(),
        value: Some(Value::Tiles(Arc::new(tiles))),
    };
    run(doc, vec![set]);
}

/// All that the project in `path` says it has is in it, on a computer that never saw it.
fn is_whole(path: &Path, count: usize) {
    let nowhere = tempfile::tempdir().unwrap();
    let project = Project::open(path).unwrap();
    let names = needed(&project.stage);
    assert_eq!(names.len(), count);
    let blocks = Blocks::new(nowhere.path(), Some(path));
    for name in names {
        blocks.read(name).unwrap();
    }
}

fn reads_all(doc: &Document) {
    for name in needed(doc.stage()) {
        doc.pixels.blocks.read(name).unwrap();
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What is left in a cache when all who used it are gone.
fn is_empty(cache: &Path) -> bool {
    std::fs::read_dir(cache).map_or(true, |mut all| all.next().is_none())
}

fn close(mut doc: Document) {
    doc.new_project();
    until("closed", || {
        doc.poll_closing_links();
        !doc.has_closing_links() && !doc.is_putting_away()
    });
}

#[test]
fn a_painted_project_opens_whole_elsewhere_and_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let (cache, path) = (dir.path().join("one"), dir.path().join("a.bae"));
    let mut doc = document(&cache);
    with_photo(&mut doc);
    paint(&mut doc, 0..30, 0);
    doc.save_as(&path).unwrap();
    is_whole(&path, 30);
    paint(&mut doc, 10..40, 100);
    doc.save().unwrap();
    is_whole(&path, 40);
    // Undone, what was painted over is there; and saved so.
    let me = doc.author.clone();
    doc.project.stage.undo(&me).unwrap();
    doc.say_blocks();
    reads_all(&doc);
    doc.save_as(&dir.path().join("b.bae")).unwrap();
    is_whole(&dir.path().join("b.bae"), 30);
    is_whole(&path, 40);
    let mut other = opened(&dir.path().join("two"), &path);
    reads_all(&other);
    other.poll_blocks();
    assert!(other.take_sharing_notices().is_empty());
    close(doc);
    until("clean", || is_empty(&cache));
}

#[test]
fn a_project_without_photos_makes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut doc = document(&cache);
    let comp = Op::CreatePrim {
        path: PrimPath::new("/a").unwrap(),
        specifier: Default::default(),
        prim_type: Some(PrimType::COMP),
        index: None,
    };
    run(&mut doc, vec![comp]);
    let path = dir.path().join("a.bae");
    doc.save_as(&path).unwrap();
    doc.save_copy(&dir.path().join("copy.bae")).unwrap();
    doc.poll_blocks();
    let copy = Project::open(dir.path().join("copy.bae")).unwrap();
    assert!(!copy.manifest.extra.contains_key(super::COPY_OF));
    close(doc);
    assert!(!cache.exists());
}

/// The program crashed: what was auto-saved opens on this computer and on another; without the
/// project beside it, it is said what is missing.
#[test]
fn an_auto_saved_copy_has_what_was_not_saved_and_finds_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let to = |name: &str| dir.path().join(name);
    let mut doc = document(&to("one"));
    with_photo(&mut doc);
    paint(&mut doc, 0..60, 0);
    doc.save_as(&to("a.bae")).unwrap();
    paint(&mut doc, 60..64, 0);
    doc.save_copy(&to("auto.bae")).unwrap();
    // (And once more over it; nothing of it is left in the cache.)
    doc.save_copy(&to("auto.bae")).unwrap();
    drop(doc);
    let mut copy = opened(&to("two"), &to("auto.bae"));
    assert_eq!(needed(copy.stage()).len(), 64);
    reads_all(&copy);
    // Saved, it is a project of its own.
    copy.save_as(&to("b.bae")).unwrap();
    is_whole(&to("b.bae"), 64);
    let saved = Project::open(to("b.bae")).unwrap();
    assert!(!saved.manifest.extra.contains_key(super::COPY_OF));
    // The project is gone, and this computer has nothing.
    std::fs::remove_file(to("a.bae")).unwrap();
    let mut copy = opened(&to("three"), &to("auto.bae"));
    let mut told = Vec::new();
    until("told", || {
        copy.poll_blocks();
        told.extend(copy.take_sharing_notices());
        !told.is_empty()
    });
    let [
        SharingNotice::MissingPixels {
            places: 60,
            saved: false,
            layers,
        },
    ] = &told[..]
    else {
        panic!("{told:?}");
    };
    assert_eq!(layers, &["layer"]);
    // Saved all the same, and it is said once more.
    copy.save_as(&to("c.bae")).unwrap();
    let told = copy.take_sharing_notices();
    assert!(
        matches!(
            told[..],
            [SharingNotice::MissingPixels {
                places: 60,
                saved: true,
                ..
            }]
        ),
        "{told:?}"
    );
}

/// The copy that is written in a crash has none: they are in the project's file and in the cache.
#[test]
fn the_copy_of_a_crash_finds_what_was_painted() {
    let dir = tempfile::tempdir().unwrap();
    let to = |name: &str| dir.path().join(name);
    let mut doc = document(&to("one"));
    with_photo(&mut doc);
    paint(&mut doc, 0..20, 0);
    doc.save_as(&to("a.bae")).unwrap();
    paint(&mut doc, 20..30, 0);
    doc.pixels.blocks.flush();
    std::fs::create_dir(to("recovered")).unwrap();
    let copy = to("recovered").join("a crash recovery.bae");
    doc.crash_snapshot().save(&copy).unwrap();
    drop(doc);
    let again = opened(&to("one"), &copy);
    assert_eq!(needed(again.stage()).len(), 30);
    reads_all(&again);
}

#[test]
fn a_version_and_a_branch_keep_what_was_painted_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bae");
    let mut doc = document(&dir.path().join("one"));
    with_photo(&mut doc);
    paint(&mut doc, 0..10, 0);
    let old = needed(doc.stage());
    doc.create_version("First", "").unwrap();
    paint(&mut doc, 0..10, 100);
    doc.save_as(&path).unwrap();
    let there = |names: &[BlockName]| {
        let elsewhere = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(elsewhere.path(), Some(&path));
        blocks.absent(names.iter().copied()).is_empty()
    };
    assert!(there(&old));
    // On a branch, saved while the main line is edited again.
    doc.create_branch("Dark", "", None).unwrap();
    paint(&mut doc, 0..10, 200);
    let dark = needed(doc.stage());
    doc.save().unwrap();
    assert!(there(&dark), "saved from the branch");
    paint(&mut doc, 0..10, 300);
    let dark = needed(doc.stage());
    doc.switch_line(&bae_sync::Line::Main).unwrap();
    doc.save().unwrap();
    assert!(there(&dark) && there(&old) && there(&needed(doc.stage())));
}

/// The main line's undo steps are kept while a branch is edited, and so is what they need.
#[test]
fn saving_on_a_branch_leaves_the_undo_of_the_main_line() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = document(&dir.path().join("one"));
    with_photo(&mut doc);
    paint(&mut doc, 0..30, 0);
    let first = needed(doc.stage());
    paint(&mut doc, 0..30, 100);
    doc.create_branch("Dark", "", None).unwrap();
    paint(&mut doc, 0..30, 200);
    doc.save_as(&dir.path().join("a.bae")).unwrap();
    // As a save does in the background; twice, the file it writes into is for the next time.
    let blocks = doc.pixels.blocks.clone();
    for n in 0..2 {
        blocks.clear(doc.blocks_in_use()).unwrap();
        paint(&mut doc, 30..31, 1000 + n);
        blocks.flush();
    }
    doc.pixels.blocks.set_memory(1);
    doc.switch_line(&bae_sync::Line::Main).unwrap();
    let me = doc.author.clone();
    doc.project.stage.undo(&me).unwrap();
    assert_eq!(needed(doc.stage()), first);
    reads_all(&doc);
}

/// Two have the project open: each sees what the other paints, and the last one to close it takes
/// all of it into the file.
#[test]
fn two_paint_in_one_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bae");
    let mut one = document(&dir.path().join("one"));
    with_photo(&mut one);
    paint(&mut one, 0..5, 0);
    one.save_as(&path).unwrap();
    // Before anybody is there: painted, not saved.
    paint(&mut one, 5..8, 0);
    let mut two = opened(&dir.path().join("two"), &path);
    let link = |doc: &mut Document, who: &str| {
        doc.share(ClientId::new(who).unwrap(), Arc::new(|| {}))
            .unwrap();
    };
    link(&mut one, "one");
    link(&mut two, "two");
    let both = |one: &mut Document, two: &mut Document| {
        for doc in [one, two] {
            doc.pump_sync();
            doc.poll_blocks();
        }
    };
    until("both", || {
        both(&mut one, &mut two);
        tiles(&two).len() == 8 && one.pixels.team.here && two.pixels.team.here
    });
    paint(&mut two, 8..12, 0);
    // One that was undone before, and comes back.
    until("all", || {
        both(&mut one, &mut two);
        let all = |doc: &Document| {
            let names = needed(doc.stage());
            names.len() == 12 && doc.pixels.blocks.absent(names).is_empty()
        };
        all(&one) && all(&two)
    });
    reads_all(&one);
    reads_all(&two);
    // Neither saves; the first leaves, and the last one takes all of it into the file.
    close(one);
    paint(&mut two, 12..15, 0);
    close(two);
    is_whole(&path, 15);
    assert!(!team_folder(&path).exists());
}

/// Others were here and left: whoever is alone goes on, saves, and closes.
#[test]
fn whoever_is_left_alone_saves_what_all_painted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bae");
    let mut one = document(&dir.path().join("one"));
    with_photo(&mut one);
    one.save_as(&path).unwrap();
    let mut two = opened(&dir.path().join("two"), &path);
    let link = |doc: &mut Document, who: &str| {
        doc.share(ClientId::new(who).unwrap(), Arc::new(|| {}))
            .unwrap();
    };
    link(&mut one, "one");
    link(&mut two, "two");
    let turn = |doc: &mut Document| {
        doc.pump_sync();
        doc.poll_blocks();
    };
    until("both", || {
        turn(&mut one);
        turn(&mut two);
        one.pixels.team.here && two.pixels.team.here
    });
    // Both on the empty layer, at once.
    paint(&mut one, 0..3, 0);
    paint(&mut two, 3..6, 0);
    until("all", || {
        turn(&mut one);
        turn(&mut two);
        tiles(&one).len() == 6 && tiles(&two).len() == 6
    });
    close(one);
    until("alone", || {
        turn(&mut two);
        !two.pixels.team.here
    });
    paint(&mut two, 6..9, 0);
    two.save().unwrap();
    is_whole(&path, 9);
    close(two);
    is_whole(&path, 9);
    until("clean", || {
        is_empty(&dir.path().join("one")) && is_empty(&dir.path().join("two"))
    });
}

/// Others painted, and their program ended before anybody saved: whoever opens the project next
/// has their edits, and finds the pixels beside them.
#[test]
fn what_others_left_unsaved_is_found_by_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bae");
    let mut one = document(&dir.path().join("one"));
    with_photo(&mut one);
    one.save_as(&path).unwrap();
    // As their link leaves it: the log, and the blocks beside it.
    let mut two = opened(&dir.path().join("two"), &path);
    let blocks = two.pixels.blocks.clone();
    blocks.share(Some((&team_folder(&path), "two")));
    paint(&mut two, 0..4, 0);
    blocks.flush();
    blocks.share(None);
    let names = needed(two.stage());
    let mut three = opened(&dir.path().join("three"), &path);
    assert_eq!(three.pixels.blocks.absent(names.iter().copied()).len(), 4);
    three
        .share(ClientId::new("three").unwrap(), Arc::new(|| {}))
        .unwrap();
    three.poll_blocks();
    assert_eq!(three.pixels.blocks.absent(names.iter().copied()), []);
}

/// The disk of the cache is full or away: the user hears it once, and painting goes on.
#[test]
fn it_is_said_when_what_is_painted_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut doc = document(&cache);
    std::fs::write(&cache, "").unwrap();
    with_photo(&mut doc);
    paint(&mut doc, 0..4, 0);
    let mut told = Vec::new();
    until("told", || {
        doc.poll_blocks();
        told.extend(doc.take_sharing_notices());
        !told.is_empty()
    });
    doc.poll_blocks();
    told.extend(doc.take_sharing_notices());
    assert!(
        matches!(told[..], [SharingNotice::PixelsNotWritten { .. }]),
        "{told:?}"
    );
    // Saved from memory all the same.
    std::fs::remove_file(&cache).unwrap();
    doc.save_as(&dir.path().join("a.bae")).unwrap();
    is_whole(&dir.path().join("a.bae"), 4);
}

// ---------------------------------------------------------------- originals

/// A drawing that is from an .ai file, as it is opened: the file is kept, and what is in it says
/// which one it was.
fn open_drawing(doc: &mut Document, name: &str, fingerprint: &str) {
    let originals = doc.pixels.blocks.originals();
    originals
        .put(fingerprint, "ai", fingerprint.as_bytes())
        .unwrap();
    let drawing = PrimPath::new(&format!("/{name}")).unwrap();
    let art = drawing.child("a").unwrap();
    let create = |path: &PrimPath, prim_type| Op::CreatePrim {
        path: path.clone(),
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let of = Op::SetValue {
        path: art.clone(),
        attr: "ai:of".into(),
        value: Some(Value::String(format!("{fingerprint}:3"))),
    };
    let make = vec![
        create(&drawing, PrimType::DRAWING),
        create(&art, PrimType::ART_PATH),
        of,
    ];
    run(doc, make);
}

/// Whether the project at `path` has that original in it, for a computer that never saw it.
fn has_original(path: &Path, fingerprint: &str) -> bool {
    let nowhere = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&nowhere.path().join("blocks"), Some(path));
    let read = blocks.originals().read_all(&format!("{fingerprint}.ai"));
    read.is_ok_and(|bytes| bytes == fingerprint.as_bytes())
}

#[test]
fn an_opened_file_stays_with_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let to = |name: &str| dir.path().join(name);
    let mut doc = document(&to("one"));
    open_drawing(&mut doc, "a", "aa11");
    doc.save_as(&to("a.bae")).unwrap();
    assert!(has_original(&to("a.bae"), "aa11"));
    // A version that is made of it keeps it when the drawing is deleted.
    let gone = |name: &str| Op::DeletePrim {
        path: PrimPath::new(&format!("/{name}")).unwrap(),
    };
    doc.create_version("First", "").unwrap();
    run(&mut doc, vec![gone("a")]);
    doc.save().unwrap();
    assert!(has_original(&to("a.bae"), "aa11"));
    // Without one it goes, and is back with an undo.
    let mut doc = document(&to("one"));
    open_drawing(&mut doc, "b", "bb22");
    doc.save_as(&to("b.bae")).unwrap();
    run(&mut doc, vec![gone("b")]);
    doc.save().unwrap();
    assert!(!has_original(&to("b.bae"), "bb22"));
    let me = doc.author.clone();
    doc.project.stage.undo(&me).unwrap();
    doc.say_blocks();
    doc.save().unwrap();
    assert!(has_original(&to("b.bae"), "bb22"));
    // An auto-saved copy finds it where the project is.
    doc.save_copy(&to("auto.bae")).unwrap();
    assert!(!has_original(&to("auto.bae"), "bb22"));
    let copy = opened(&to("two"), &to("auto.bae"));
    assert!(!copy.pixels.blocks.originals().is_gone("bb22.ai"));
    // Where it is nowhere that is said, and the project is saved all the same.
    std::fs::remove_file(to("b.bae")).unwrap();
    let mut copy = opened(&to("three"), &to("auto.bae"));
    let mut told = Vec::new();
    until("told", || {
        copy.poll_blocks();
        told.extend(copy.take_sharing_notices());
        !told.is_empty()
    });
    let is =
        |told: &[SharingNotice]| matches!(told, [SharingNotice::MissingOriginals { count: 1 }]);
    assert!(is(&told), "{told:?}");
    copy.save_as(&to("c.bae")).unwrap();
    let told = copy.take_sharing_notices();
    assert!(is(&told), "{told:?}");
}

#[test]
fn what_one_opens_the_other_has_and_the_last_one_saves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bae");
    let mut one = document(&dir.path().join("one"));
    // One was opened before anybody was there, and not saved.
    one.save_as(&path).unwrap();
    open_drawing(&mut one, "a", "aa11");
    let mut two = opened(&dir.path().join("two"), &path);
    let link = |doc: &mut Document, who: &str| {
        doc.share(ClientId::new(who).unwrap(), Arc::new(|| {}))
            .unwrap();
    };
    link(&mut one, "one");
    link(&mut two, "two");
    let turn = |one: &mut Document, two: &mut Document| {
        for doc in [one, two] {
            doc.pump_sync();
            doc.poll_blocks();
        }
    };
    let has = |doc: &Document, name: &str| doc.pixels.blocks.originals().len(name).is_ok();
    until("the first", || {
        turn(&mut one, &mut two);
        has(&two, "aa11.ai")
    });
    // And one while both are there, by the other one.
    open_drawing(&mut two, "b", "bb22");
    until("the second", || {
        turn(&mut one, &mut two);
        has(&one, "bb22.ai")
    });
    // Neither saves: whoever leaves last takes both into the file.
    close(two);
    close(one);
    assert!(has_original(&path, "aa11") && has_original(&path, "bb22"));
    assert!(!team_folder(&path).exists());
}

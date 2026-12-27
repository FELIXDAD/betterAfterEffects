//! The pixels of photo documents (`docs/spec/blocks.md`) in packages, collected folders and what is
//! unpacked: always in the project's own file.

use std::path::Path;
use std::sync::Arc;

use bae_blocks::{Blocks, Record, needed};
use bae_model::tiles::Content;
use bae_model::{
    AuthorId, ModelError, Op, PrimPath, PrimType, Project, TileFormat, Tiles, Value, WriteJob,
};
use bae_package::{
    PackOptions, PackSource, WarningCode, WriteOptions, collect_files, pack, unpack,
};

const FORMAT: TileFormat = TileFormat {
    side: 32,
    channels: 4,
    bytes: 1,
};
const COUNT: u32 = 90;

fn record(n: u32) -> Record {
    let pixels = (0..32 * 32).flat_map(|i: u32| (n ^ (i / 64)).to_le_bytes());
    Record::new(FORMAT, pixels.collect()).unwrap()
}

/// A layer whose first tiles are `blocks`', and `more` that nobody has.
fn painted(blocks: &Blocks, more: u32) -> Project {
    let mut project = Project::new();
    let photo = PrimPath::new("/photo").unwrap();
    let layer = PrimPath::new("/photo/layer").unwrap();
    let mut tiles = Tiles::new(FORMAT);
    let name = |n: u32| match n < COUNT {
        true => blocks.put(record(n)),
        false => record(n).name(),
    };
    let new = (0..COUNT + more).map(|n| ([n as i32 % 10, n as i32 / 10], Content::Block(name(n))));
    tiles.put(new);
    let create = |path: &PrimPath, prim_type| Op::CreatePrim {
        path: path.clone(),
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let ops = [
        create(&photo, PrimType::PHOTO),
        create(&layer, PrimType::PHOTO_LAYER),
        Op::SetValue {
            path: layer,
            attr: "pixels".into(),
            value: Some(Value::Tiles(Arc::new(tiles))),
        },
    ];
    let me = AuthorId::new("user:me").unwrap();
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
    };
    let made = project.stage.transact::<_, ModelError>(&me, "make", all);
    made.unwrap();
    project
}

/// All that was painted is in the project's file at `path`, on a computer that never saw it.
fn check(path: &Path) {
    let project = Project::open(path).unwrap();
    let names = needed(&project.stage);
    assert!(names.len() >= COUNT as usize);
    let cache = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(cache.path(), Some(path));
    for n in 0..COUNT {
        let record = record(n);
        assert!(*blocks.read(record.name()).unwrap() == record);
    }
    let beside = path.parent().unwrap().join("assets/blocks");
    assert!(!beside.exists());
}

#[test]
fn pixels_go_along_wherever_the_project_goes() {
    let dir = tempfile::tempdir().unwrap();
    let to = |path: &str| dir.path().join(path);
    let blocks = Blocks::new(&to("cache"), None);
    let mut project = painted(&blocks, 0);
    // Not saved yet: what is packed is what is open.
    let source = PackSource::project(&project).with_blocks(Some(&blocks));
    let (options, write) = (PackOptions::default(), WriteOptions::default());
    let report = pack(&source, &to("Film.baez"), &options, write).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    check(&to("Film.baez"));
    collect_files(&source, &to("collected/Film.bae"), &options).unwrap();
    check(&to("collected/Film.bae"));
    // Unpacked, they stay in the file; and so once more from there, with nobody who has it open.
    unpack(&to("Film.baez"), &to("received/Film.bae")).unwrap();
    check(&to("received/Film.bae"));
    let received = Project::open(to("received/Film.bae")).unwrap();
    let source = PackSource::project(&received);
    pack(
        &source,
        &to("Again.baez"),
        &options,
        WriteOptions::default(),
    )
    .unwrap();
    check(&to("Again.baez"));
    // Saved as `.baez`, as the app does it.
    let save = blocks.for_save(needed(&project.stage), true).unwrap();
    let contents = project.contents().also(save.embed, save.forget);
    let saved = contents.write(&to("Saved.baez"), WriteJob::default());
    project.saved(&saved.unwrap());
    check(&to("Saved.baez"));
    unpack(&to("Saved.baez"), &to("last/Film.bae")).unwrap();
    check(&to("last/Film.bae"));
}

#[test]
fn pixels_that_are_nowhere_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let project = painted(&blocks, 3);
    let source = PackSource::project(&project).with_blocks(Some(&blocks));
    let out = dir.path().join("Film.baez");
    let report = pack(
        &source,
        &out,
        &PackOptions::default(),
        WriteOptions::default(),
    )
    .unwrap();
    assert!(!report.is_self_contained());
    let [warning] = &report.warnings[..] else {
        panic!("{:?}", report.warnings);
    };
    assert_eq!(warning.code, WarningCode::MissingPixels);
    assert!(
        warning.message.starts_with("3 tile(s)"),
        "{}",
        warning.message
    );
    assert!(
        warning.message.ends_with(": /photo/layer"),
        "{}",
        warning.message
    );
    check(&out);
}

/// The file that a drawing was opened from goes along, too; one that is nowhere is reported.
#[test]
fn originals_go_along() {
    let dir = tempfile::tempdir().unwrap();
    let to = |path: &str| dir.path().join(path);
    let blocks = Blocks::new(&to("cache"), None);
    let mut project = Project::new();
    let drawing = PrimPath::new("/drawing").unwrap();
    let make = |tx: &mut bae_model::Transaction<'_>| {
        tx.apply(Op::CreatePrim {
            path: drawing.clone(),
            specifier: Default::default(),
            prim_type: Some(PrimType::DRAWING),
            index: None,
        })?;
        tx.apply(Op::SetValue {
            path: drawing.clone(),
            attr: "ai:of".into(),
            value: Some(Value::String("abc123".into())),
        })
        .map(|_| ())
    };
    let me = AuthorId::new("user:me").unwrap();
    let made = project.stage.transact::<_, ModelError>(&me, "open", make);
    made.unwrap();
    let source = PackSource::project(&project).with_blocks(Some(&blocks));
    let options = PackOptions::default();
    let report = pack(&source, &to("a.baez"), &options, WriteOptions::default()).unwrap();
    let codes: Vec<_> = report.warnings.iter().map(|w| w.code).collect();
    assert_eq!(codes, [WarningCode::MissingOriginals]);
    assert!(!report.is_self_contained());
    blocks.originals().put("abc123", "ai", b"the file").unwrap();
    let source = PackSource::project(&project).with_blocks(Some(&blocks));
    let report = pack(&source, &to("b.baez"), &options, WriteOptions::default()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    unpack(&to("b.baez"), &to("received/b.bae")).unwrap();
    for file in ["b.baez", "received/b.bae"] {
        let elsewhere = Blocks::new(&to("elsewhere/blocks"), Some(&to(file)));
        let read = elsewhere.originals().read_all("abc123.ai").unwrap();
        assert_eq!(read, b"the file", "{file}");
    }
}

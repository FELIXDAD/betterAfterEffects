//! The power is cut in the middle of a save: what opens is the project as it was before or as it
//! was saved, with all blocks it says it has. (In a file of its own: it changes from what size on
//! files are written at their end, for the whole program.)

use std::sync::Arc;

use bae_blocks::{Blocks, Record, needed};
use bae_model::tiles::Content;
use bae_model::{
    AuthorId, ModelError, Op, PrimPath, PrimType, Project, TileFormat, Tiles, Value, WriteJob,
};

const FORMAT: TileFormat = TileFormat {
    side: 32,
    channels: 4,
    bytes: 1,
};

/// 4 KB that do not pack.
fn record(n: u32) -> Record {
    let mut x = n.wrapping_mul(2_654_435_761) | 1;
    let next = |_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    Record::new(FORMAT, (0..32 * 32 * 4).map(next).collect()).unwrap()
}

fn run(project: &mut Project, ops: Vec<Op>) {
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
    };
    let me = AuthorId::new("user:me").unwrap();
    let done = project.stage.transact::<_, ModelError>(&me, "edit", all);
    done.unwrap();
}

#[test]
fn a_power_cut_in_a_save_leaves_a_project_with_all_its_blocks() {
    bae_model::project::write_at_end_from(1 << 10);
    let dir = tempfile::tempdir().unwrap();
    let blocks = Blocks::new(&dir.path().join("cache"), None);
    let file = dir.path().join("a.bae");
    let mut project = Project::new();
    let photo = PrimPath::new("/photo").unwrap();
    let layer = PrimPath::new("/photo/layer").unwrap();
    let create = |path: &PrimPath, prim_type| Op::CreatePrim {
        path: path.clone(),
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let make = vec![
        create(&photo, PrimType::PHOTO),
        create(&layer, PrimType::PHOTO_LAYER),
    ];
    run(&mut project, make);
    let mut tiles = Tiles::new(FORMAT);
    // Two saves: the second goes behind the first.
    let mut images = Vec::new();
    for places in [0..60, 40..90] {
        let new = places.map(|n: i32| {
            let block = blocks.put(record(n as u32 + 100 * images.len() as u32));
            ([n % 10, n / 10], Content::Block(block))
        });
        tiles.put(new.collect::<Vec<_>>());
        let set = Op::SetValue {
            path: layer.clone(),
            attr: "pixels".into(),
            value: Some(Value::Tiles(Arc::new(tiles.clone()))),
        };
        run(&mut project, vec![set]);
        let save = blocks.for_save(needed(&project.stage), true).unwrap();
        assert_eq!(save.missing, []);
        let contents = project.contents().also(save.embed, save.forget);
        let saved = contents.write(&file, WriteJob::default()).unwrap();
        project.saved(&saved);
        blocks.saved(Some(&file));
        images.push(std::fs::read(&file).unwrap());
    }
    let [before, after] = &images[..] else {
        panic!("two saves");
    };
    assert!(after.starts_with(before), "written at the end only");
    // Cut off anywhere, and closer and closer to the end, where the lists are.
    let new = after.len() - before.len();
    let even = (0..40).map(|i| new * i / 40);
    let late = (0..60).map(|i| new - 1 - i * i * 7 % new);
    let cuts: Vec<usize> = even.chain(late).chain([new]).collect();
    // How many blocks the project has that opens.
    let opened = |kept: usize| {
        let torn = dir.path().join(format!("{kept}.bae"));
        std::fs::write(&torn, &after[..before.len() + kept]).unwrap();
        let opened = Project::open(&torn).unwrap();
        let names = needed(&opened.stage);
        let there = Blocks::new(&dir.path().join("elsewhere"), Some(&torn));
        assert_eq!(there.absent(names.iter().copied()), [], "{kept} of {new}");
        for name in &names {
            there.read(*name).unwrap();
        }
        names.len()
    };
    // (Side by side: whoever opens such a file waits a moment for the one who may be writing it.)
    let mut seen = [0, 0];
    std::thread::scope(|scope| {
        let all: Vec<_> = cuts
            .iter()
            .map(|kept| scope.spawn(|| opened(*kept)))
            .collect();
        for (kept, one) in cuts.iter().zip(all) {
            let count = one.join().unwrap();
            assert!([60, 90].contains(&count), "{kept} of {new}: {count}");
            seen[usize::from(count == 90)] += 1;
        }
    });
    assert!(seen[0] > 80 && seen[1] > 0, "{seen:?}");
}

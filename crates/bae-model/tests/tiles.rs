//! Tiles that several people paint at once, in projects (`docs/spec/blocks.md`).

use std::sync::Arc;

use bae_model::tiles::Content;
use bae_model::{
    AuthorId, BlockName, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Sublayer,
    SublayerId, TileFormat, Tiles, Value,
};

const FORMAT: TileFormat = TileFormat {
    side: 256,
    channels: 4,
    bytes: 1,
};

fn layer() -> PrimPath {
    PrimPath::new("/layer").unwrap()
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn root() -> SublayerId {
    SublayerId::root()
}

fn run(stage: &mut Stage, op: Op) {
    let all = |tx: &mut bae_model::Transaction<'_>| tx.apply(op).map(|_| ());
    stage.transact::<_, ModelError>(&me(), "edit", all).unwrap();
}

fn set(stage: &mut Stage, tiles: Tiles) {
    let op = Op::SetValue {
        path: layer(),
        attr: "pixels".into(),
        value: Some(Value::Tiles(Arc::new(tiles))),
    };
    run(stage, op);
}

fn get(stage: &Stage) -> Tiles {
    match stage.prim(&layer()).unwrap().value("pixels") {
        Some(Value::Tiles(t)) => (**t).clone(),
        None => Tiles::new(FORMAT),
        other => panic!("{other:?}"),
    }
}

fn block(n: u32) -> Content {
    let mut name = [0; 16];
    name[..4].copy_from_slice(&n.to_le_bytes());
    // (Names are of a hash: nothing in them is alike.)
    let mut x = u64::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for byte in &mut name[4..] {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        *byte = (x >> 56) as u8;
    }
    Content::Block(BlockName(name))
}

fn paint(stage: &mut Stage, places: &[([i32; 2], u32)]) {
    let mut tiles = get(stage);
    tiles.put(places.iter().map(|(at, n)| (*at, block(*n))));
    set(stage, tiles);
}

fn at(stage: &Stage, at: [i32; 2]) -> Vec<u32> {
    let number = |c: &bae_model::tiles::Tile| match c.content {
        Content::Block(name) => u32::from_le_bytes(name.0[..4].try_into().unwrap()),
        Content::Nothing | Content::Beneath => 0,
    };
    get(stage).at(at).iter().map(number).collect()
}

/// A layer of `side` × `side` tiles, 1000, 1001 …
fn start(side: i32) -> Stage {
    let mut stage = Stage::new();
    let create = Op::CreatePrim {
        path: layer(),
        specifier: Specifier::Def,
        prim_type: Some(PrimType::PHOTO_LAYER),
        index: None,
    };
    run(&mut stage, create);
    let mut tiles = Tiles::new(FORMAT);
    let places = (0..side).flat_map(|y| (0..side).map(move |x| [x, y]));
    tiles.put(places.zip(1000..).map(|(at, n)| (at, block(n))));
    set(&mut stage, tiles);
    stage
}

fn bytes(stage: &Stage) -> Vec<u8> {
    stage.sublayer(&root()).unwrap().export_snapshot().unwrap()
}

/// The project opened on another computer.
fn copy(stage: &Stage) -> Stage {
    let layer = Sublayer::from_snapshot(root(), &bytes(stage)).unwrap();
    Stage::from_sublayers(vec![layer]).unwrap()
}

fn meet(a: &mut Stage, b: &mut Stage) {
    let since = |s: &Stage| s.sublayer(&root()).unwrap().version();
    let of_a = a
        .sublayer(&root())
        .unwrap()
        .export_updates(&since(b))
        .unwrap();
    let of_b = b
        .sublayer(&root())
        .unwrap()
        .export_updates(&since(a))
        .unwrap();
    a.import_updates(&root(), &of_b).unwrap();
    b.import_updates(&root(), &of_a).unwrap();
    assert_eq!(get(a), get(b));
}

#[test]
fn a_stroke_is_undone_and_done_again_and_is_there_when_the_project_is_opened() {
    for side in [3, 40] {
        let mut stage = start(side);
        paint(&mut stage, &[([0, 0], 1), ([1, 0], 2)]);
        paint(&mut stage, &[([1, 0], 3), ([-1, 5], 4)]);
        let there = |s: &Stage| [[0, 0], [1, 0], [-1, 5], [2, 0]].map(|p| at(s, p));
        let done = [vec![1], vec![3], vec![4], vec![1002]];
        assert_eq!(there(&stage), done);
        assert_eq!(there(&copy(&stage)), done);
        stage.undo(&me()).unwrap();
        let before = [vec![1], vec![2], vec![], vec![1002]];
        assert_eq!(there(&stage), before, "{side}");
        assert_eq!(there(&copy(&stage)), before);
        stage.redo(&me()).unwrap();
        assert_eq!(there(&stage), done);
        stage.undo(&me()).unwrap();
        stage.undo(&me()).unwrap();
        assert_eq!(at(&stage, [1, 0]), [1001]);
        assert_eq!(get(&copy(&stage)), get(&stage));
    }
}

#[test]
fn two_people_paint_and_one_undoes() {
    for side in [3, 40] {
        let mut a = start(side);
        let mut b = copy(&a);
        paint(&mut a, &[([0, 0], 1), ([1, 1], 2)]);
        paint(&mut b, &[([1, 1], 7), ([2, 2], 8)]);
        meet(&mut a, &mut b);
        let there = |s: &Stage, p| {
            let mut all = at(s, p);
            all.sort_unstable();
            all
        };
        assert_eq!(there(&b, [0, 0]), [1]);
        assert_eq!(there(&b, [1, 1]), [2, 7], "{side}");
        assert_eq!(there(&a, [2, 2]), [8]);
        // Theirs stays, on what was there before.
        a.undo(&me()).unwrap();
        meet(&mut a, &mut b);
        assert_eq!(at(&b, [0, 0]), [1000]);
        assert_eq!(at(&b, [1, 1]), [1004 + (side as u32 - 3), 7]);
    }
}

/// On a new layer, on which nothing is yet: nobody replaces what the other paints.
#[test]
fn two_people_paint_first_on_an_empty_layer() {
    let mut a = start(0);
    run(
        &mut a,
        Op::SetValue {
            path: layer(),
            attr: "pixels".into(),
            value: None,
        },
    );
    let mut b = copy(&a);
    paint(&mut a, &[([0, 0], 1), ([1, 0], 2)]);
    paint(&mut b, &[([1, 0], 7), ([2, 0], 8)]);
    meet(&mut a, &mut b);
    let there = |s: &Stage| {
        let mut all = [0, 1, 2].map(|x| at(s, [x, 0]));
        for place in &mut all {
            place.sort_unstable();
            // (Nothing, below what others painted.)
            place.retain(|n| *n != 0);
        }
        all
    };
    assert_eq!(get(&a).left_out, 0);
    assert_eq!(there(&b), [vec![1], vec![2, 7], vec![8]]);
    // One goes on, and takes it all back; the other's stays.
    paint(&mut a, &[([3, 0], 3)]);
    meet(&mut a, &mut b);
    a.undo(&me()).unwrap();
    a.undo(&me()).unwrap();
    meet(&mut a, &mut b);
    assert_eq!(there(&b), [vec![], vec![7], vec![8]]);
    assert_eq!(there(&copy(&a)), there(&b));
    a.redo(&me()).unwrap();
    meet(&mut a, &mut b);
    assert_eq!(there(&b), [vec![1], vec![2, 7], vec![8]]);
    // Two who begin in different formats: one of them counts, and the other can be taken out.
    let mut a = start(0);
    let nothing = Op::SetValue {
        path: layer(),
        attr: "pixels".into(),
        value: None,
    };
    run(&mut a, nothing);
    let mut b = copy(&a);
    paint(&mut a, &[([0, 0], 1)]);
    let mut other = Tiles::new(TileFormat { bytes: 2, ..FORMAT });
    other.put([([1, 0], block(9))]);
    set(&mut b, other);
    meet(&mut a, &mut b);
    assert_eq!((get(&a).len(), get(&a).left_out), (1, 1));
    let left = a.sublayer(&root()).unwrap().left_out(&layer(), "pixels");
    assert_eq!(left.len(), 1);
}

#[test]
fn a_deleted_layer_comes_back_with_its_pixels() {
    let mut stage = start(9);
    paint(&mut stage, &[([0, 0], 1)]);
    let was = get(&stage);
    run(&mut stage, Op::DeletePrim { path: layer() });
    stage.undo(&me()).unwrap();
    let names = |t: &Tiles| t.blocks().collect::<Vec<_>>();
    assert_eq!(names(&get(&stage)), names(&was));
    paint(&mut stage, &[([0, 0], 5)]);
    assert_eq!(at(&copy(&stage), [0, 0]), [5]);
}

#[test]
fn what_was_painted_on_a_picture_that_was_replaced_can_be_taken_out() {
    let mut a = start(3);
    let mut b = copy(&a);
    let mut smaller = Tiles::new(FORMAT);
    smaller.put([([0, 0], block(50))]);
    set(&mut a, smaller);
    paint(&mut b, &[([2, 2], 7)]);
    meet(&mut a, &mut b);
    assert_eq!((at(&b, [0, 0]), at(&b, [2, 2])), (vec![50], vec![]));
    assert_eq!(get(&b).left_out, 1);
    let left = b.sublayer(&root()).unwrap().left_out(&layer(), "pixels");
    let [Value::Tiles(left)] = &left[..] else {
        panic!("{left:?}");
    };
    assert_eq!(left.at([2, 2])[0].content, block(7));
}

/// What the project grows by with every stroke, however many there were.
#[test]
fn a_stroke_adds_little_to_the_project() {
    let mut stage = start(40);
    let mut size = bytes(&stage).len();
    for round in 0..3u32 {
        for n in 0..200u32 {
            let (x, y) = ((n * 7 % 37) as i32, (n * 13 % 38) as i32);
            let places: Vec<_> = (0..12)
                .map(|i| ([x + i % 4, y + i / 4], round * 10_000 + n * 12 + i as u32))
                .collect();
            paint(&mut stage, &places);
        }
        let now = bytes(&stage).len();
        // Twelve tiles: 200 bytes of names.
        assert!((now - size) / 200 < 3500, "{round}: {}", (now - size) / 200);
        size = now;
    }
}

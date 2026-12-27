//! Outlines that several people edit at once, in projects (`docs/spec/draw-model.md` §7).

use std::sync::Arc;

use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{
    AuthorId, Change, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Sublayer, SublayerId,
    Value,
};

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn root() -> SublayerId {
    SublayerId::root()
}

const SQUARE: [[f64; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

fn outline(points: &[[f64; 2]]) -> Outline {
    Outline::new(vec![Contour {
        closed: true,
        anchors: points.iter().map(|p| Anchor::corner(*p)).collect(),
    }])
}

fn run(stage: &mut Stage, ops: Vec<Op>) {
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op))?;
        Ok::<_, ModelError>(())
    };
    stage.transact(&me(), "edit", all).unwrap();
}

fn set(stage: &mut Stage, value: Outline) {
    let op = Op::SetValue {
        path: p("/a"),
        attr: "path".into(),
        value: Some(Value::Outline(Arc::new(value))),
    };
    run(stage, vec![op]);
}

fn get(stage: &Stage) -> Outline {
    match stage.prim(&p("/a")).unwrap().value("path") {
        Some(Value::Outline(o)) => (**o).clone(),
        other => panic!("{other:?}"),
    }
}

fn points(stage: &Stage) -> Vec<[f64; 2]> {
    get(stage).anchors().map(|a| a.at).collect()
}

fn move_to(stage: &mut Stage, i: usize, at: [f64; 2]) {
    let mut o = get(stage);
    o.contours[0].anchors[i].at = at;
    set(stage, o);
}

fn start() -> Stage {
    let mut stage = Stage::new();
    let create = |path: &str, prim_type| Op::CreatePrim {
        path: p(path),
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index: None,
    };
    run(&mut stage, vec![create("/a", PrimType::ART_PATH)]);
    set(&mut stage, outline(&SQUARE));
    stage
}

fn bytes(stage: &Stage) -> Vec<u8> {
    stage.sublayer(&root()).unwrap().export_snapshot().unwrap()
}

/// The project on another computer.
fn copy(stage: &Stage) -> Stage {
    let layer = Sublayer::from_snapshot(root(), &bytes(stage)).unwrap();
    Stage::from_sublayers(vec![layer]).unwrap()
}

fn hear(stage: &mut Stage, other: &Stage) -> Vec<Change> {
    stage
        .import_updates(&root(), &bytes(other))
        .unwrap()
        .changes
}

#[test]
fn two_people_move_two_anchors_and_each_takes_back_their_own() {
    let mut a = start();
    let mut b = copy(&a);
    assert_eq!(get(&b), get(&a));
    move_to(&mut a, 0, [-1.0, -1.0]);
    move_to(&mut b, 2, [12.0, 12.0]);
    let changes = hear(&mut a, &b);
    let is = |c: &Change| matches!(c, Change::AttrChanged { attr, .. } if attr == "path");
    assert!(changes.iter().any(is), "{changes:?}");
    hear(&mut b, &a);
    let both = [[-1.0, -1.0], [10.0, 0.0], [12.0, 12.0], [0.0, 10.0]];
    assert_eq!((points(&a), points(&b)), (both.to_vec(), both.to_vec()));
    // A takes back their own; it is done again; then B theirs.
    a.undo(&me()).unwrap();
    assert_eq!(points(&a), [SQUARE[0], SQUARE[1], [12.0, 12.0], SQUARE[3]]);
    a.redo(&me()).unwrap();
    assert_eq!(points(&a), both);
    hear(&mut b, &a);
    b.undo(&me()).unwrap();
    hear(&mut a, &b);
    let expected = [[-1.0, -1.0], SQUARE[1], SQUARE[2], SQUARE[3]];
    assert_eq!(
        (points(&a), points(&b)),
        (expected.to_vec(), expected.to_vec())
    );
    assert_eq!(points(&copy(&a)), expected);
}

/// The project is saved by one, sent around, and nobody who edited it is there any more.
#[test]
fn it_comes_together_in_any_order_when_everybody_has_left() {
    let first = start();
    let edited = [0, 1, 2].map(|i| {
        let mut stage = copy(&first);
        move_to(&mut stage, i, [i as f64, 50.0]);
        bytes(&stage)
    });
    let expected = [[0.0, 50.0], [1.0, 50.0], [2.0, 50.0], [0.0, 10.0]];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut late = copy(&first);
        for i in order {
            late.import_updates(&root(), &edited[i]).unwrap();
        }
        assert_eq!(points(&late), expected, "{order:?}");
        // And opened again, by somebody who goes on.
        let mut again = copy(&late);
        assert_eq!(points(&again), expected, "{order:?}");
        move_to(&mut again, 3, [3.0, 50.0]);
        hear(&mut late, &again);
        assert_eq!(points(&late)[..3], expected[..3], "{order:?}");
        assert_eq!(points(&late)[3], [3.0, 50.0]);
    }
}

/// Deleted and brought back it is the same outline, that others can go on with.
#[test]
fn a_deleted_path_comes_back_with_its_outline() {
    let mut a = start();
    run(&mut a, vec![Op::DeletePrim { path: p("/a") }]);
    a.undo(&me()).unwrap();
    assert_eq!(points(&a), SQUARE);
    let mut b = copy(&a);
    move_to(&mut a, 1, [11.0, 0.0]);
    move_to(&mut b, 3, [0.0, 11.0]);
    hear(&mut a, &b);
    assert_eq!(points(&a), [SQUARE[0], [11.0, 0.0], SQUARE[2], [0.0, 11.0]]);
    // Taken away, and back.
    let clear = Op::SetValue {
        path: p("/a"),
        attr: "path".into(),
        value: None,
    };
    let was = points(&a);
    run(&mut a, vec![clear]);
    assert!(a.prim(&p("/a")).unwrap().value("path").is_none());
    assert!(copy(&a).prim(&p("/a")).unwrap().value("path").is_none());
    a.undo(&me()).unwrap();
    assert_eq!((points(&a), points(&copy(&a))), (was.clone(), was));
}

/// Replaced by another outline while somebody edited it: theirs is not in it, that is known, also
/// to who opens the project later, and it is still there.
#[test]
fn what_did_not_fit_is_known_and_still_there() {
    let mut a = start();
    let mut b = copy(&a);
    let triangle = [[0.0, 0.0], [4.0, 0.0], [2.0, 3.0]];
    set(&mut a, outline(&triangle));
    move_to(&mut b, 0, [-9.0, 0.0]);
    hear(&mut a, &b);
    let later = copy(&a);
    for stage in [&a, &later] {
        assert_eq!(points(stage), triangle);
        assert_eq!(get(stage).left_out, 1);
        let left = stage.sublayer(&root()).unwrap().left_out(&p("/a"), "path");
        let [Value::Outline(left)] = left.as_slice() else {
            panic!("{left:?}")
        };
        assert_eq!(left.anchors().next().unwrap().at, [-9.0, 0.0]);
    }
}

/// A preview shows an outline as it will be, and writes nothing.
#[test]
fn a_preview_is_not_written() {
    let mut a = start();
    let before = bytes(&a).len();
    let mut o = get(&a);
    o.contours[0].anchors[0].at = [-3.000_000_04, 0.0];
    let op = Op::SetValue {
        path: p("/a"),
        attr: "path".into(),
        value: Some(Value::Outline(Arc::new(o))),
    };
    a.preview(&me(), &|_| true, |tx| tx.apply(op)).unwrap();
    assert_eq!(points(&a)[0], [-3.0, 0.0]);
    a.end_preview();
    assert_eq!((points(&a), bytes(&a).len()), (SQUARE.to_vec(), before));
    move_to(&mut a, 0, [-4.0, 0.0]);
    assert_eq!(points(&copy(&a))[0], [-4.0, 0.0]);
}

//! What a layer of a comp shows whose source is a photo document, or a part of one.

use bae_model::document::{self, CORNER, SIZE, TAKE, Take};
use bae_model::{
    AuthorId, ModelError, Op, PrimPath, PrimType, Project, Stage, Value, layer_styles,
};

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn edit(stage: &mut Stage, ops: Vec<Op>) {
    let author = AuthorId::new("user:test").unwrap();
    let all = |tx: &mut bae_model::Transaction<'_>| {
        ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
    };
    let done = stage.transact::<_, ModelError>(&author, "edit", all);
    done.unwrap();
}

fn set(stage: &mut Stage, path: &str, attr: &str, value: Value) {
    let op = Op::SetValue {
        path: p(path),
        attr: attr.into(),
        value: Some(value),
    };
    edit(stage, vec![op]);
}

const LAYER: &str = "/comps/c/layers/l";
const PHOTO: &str = "/photos/p";
const PIXELS: &str = "/photos/p/layers/group/pixels";
const BOARD: &str = "/photos/p/layers/board";

/// A document of 800 × 600 with a group and an artboard, and a comp with a layer.
fn stage() -> Stage {
    let mut stage = Stage::new();
    let create = |(path, prim_type): (&str, PrimType)| Op::CreatePrim {
        path: p(path),
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let prims = [
        ("/comps", PrimType::FOLDER),
        ("/comps/c", PrimType::COMP),
        ("/comps/c/layers", PrimType::FOLDER),
        (LAYER, PrimType::LAYER),
        ("/photos", PrimType::FOLDER),
        (PHOTO, PrimType::PHOTO),
        ("/photos/p/layers", PrimType::FOLDER),
        ("/photos/p/layers/group", PrimType::PHOTO_LAYER),
        (PIXELS, PrimType::PHOTO_LAYER),
        (BOARD, PrimType::PHOTO_LAYER),
    ];
    edit(&mut stage, prims.map(create).to_vec());
    set(&mut stage, PHOTO, "width", Value::Int(800));
    set(&mut stage, PHOTO, "height", Value::Int(600));
    set(&mut stage, BOARD, "kind", Value::Enum("artboard".into()));
    set(&mut stage, BOARD, "position", Value::Vec2([50.0, 60.0]));
    set(&mut stage, BOARD, "board:size", Value::Vec2([300.0, 200.0]));
    stage
}

#[test]
fn a_photo_document_and_its_parts_are_stills() {
    let mut stage = stage();
    let whole = document::photo(&stage, &p(PHOTO)).unwrap();
    assert_eq!((&whole.photo, &whole.layer), (&p(PHOTO), &None));
    assert_eq!((whole.origin, whole.size), ([0, 0], [800, 600]));
    // A layer is as large as the canvas, however deep it is; an artboard is as large as it is.
    let layer = document::photo(&stage, &p(PIXELS)).unwrap();
    assert_eq!((layer.photo, layer.layer), (p(PHOTO), Some(p(PIXELS))));
    assert_eq!((layer.origin, layer.size), ([0, 0], [800, 600]));
    let board = document::photo(&stage, &p(BOARD)).unwrap();
    assert_eq!((board.origin, board.size), ([50, 60], [300, 200]));
    assert_eq!(document::still(&stage, &p(BOARD)), Some([300.0, 200.0]));
    // Nothing else is one.
    for other in ["/comps/c", LAYER, "/photos", "/photos/p/layers", "/none"] {
        assert_eq!(document::photo(&stage, &p(other)), None, "{other}");
        assert_eq!(document::still(&stage, &p(other)), None, "{other}");
    }
    // Who shows it can count from elsewhere.
    let seen = |stage: &Stage| {
        let who = stage.prim(&p(LAYER)).unwrap();
        let shown = document::photo(stage, &p(PIXELS)).unwrap().seen_by(&who);
        (shown.origin, shown.size, Take::of(&who))
    };
    assert_eq!(seen(&stage), ([0, 0], [800, 600], Take::Look));
    set(&mut stage, LAYER, CORNER, Value::Vec2([-20.0, 30.0]));
    set(&mut stage, LAYER, SIZE, Value::Vec2([100.0, 50.0]));
    set(&mut stage, LAYER, TAKE, Value::Enum("content".into()));
    assert_eq!(seen(&stage), ([-20, 30], [100, 50], Take::Content));
}

/// The styles of a layer that is shown as it is seen in its document are in the picture: who shows
/// it does not do them again.
#[test]
fn styles_are_done_once() {
    let mut stage = stage();
    let styles = p(PIXELS).child(layer_styles::PRIM).unwrap();
    let create = Op::CreatePrim {
        path: styles.clone(),
        specifier: Default::default(),
        prim_type: Some(PrimType::EFFECT),
        index: None,
    };
    edit(&mut stage, vec![create]);
    set(&mut stage, LAYER, "source", Value::PrimRef(p(PIXELS)));
    let of = |stage: &Stage| layer_styles::effective_styles(stage, &p(LAYER));
    assert_eq!(of(&stage), None);
    set(&mut stage, LAYER, TAKE, Value::Enum("content".into()));
    assert_eq!(of(&stage), Some(styles));
}

/// A project that does not say any of it is saved without a word of it; one that does says the
/// same when it is opened again.
#[test]
fn only_who_says_it_has_it_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::new();
    project.stage = stage();
    let says = |project: &Project| {
        let who = project.stage.prim(&p(LAYER)).unwrap();
        [TAKE, CORNER, SIZE].map(|attr| who.value(attr).cloned())
    };
    let names = |project: &Project| {
        let all = bae_model::export_flattened_json(&project.stage).to_string();
        [TAKE, CORNER, SIZE].map(|attr| all.contains(attr))
    };
    let path = dir.path().join("Plain.bae");
    project.save_as(&path).unwrap();
    let plain = Project::open(&path).unwrap();
    assert_eq!(says(&plain), [None, None, None]);
    assert_eq!(names(&plain), [false; 3]);
    let values = [
        Value::Enum("content".into()),
        Value::Vec2([5.0, 6.0]),
        Value::Vec2([70.0, 80.0]),
    ];
    for (attr, value) in [TAKE, CORNER, SIZE].into_iter().zip(&values) {
        set(&mut project.stage, LAYER, attr, value.clone());
    }
    let path = dir.path().join("Says.bae");
    project.save_as(&path).unwrap();
    let opened = Project::open(&path).unwrap();
    assert_eq!(says(&opened), values.map(Some));
}

//! What is in a photo document, and what clips what.

use bae_model::{AuthorId, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Value};
use bae_photo::query::{self, ColorMode, LayerKind};

const PHOTO: &str = "/photos/poster";

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn layer(name: &str) -> PrimPath {
    p(&format!("{PHOTO}/layers/{name}"))
}

fn edit(stage: &mut Stage, ops: Vec<Op>) {
    stage
        .transact(&AuthorId::system(), "make", |tx| {
            ops.into_iter()
                .try_for_each(|op| tx.apply(op).map(|_| ()))?;
            Ok::<_, ModelError>(())
        })
        .unwrap();
}

fn create(path: PrimPath, prim_type: PrimType, index: Option<usize>) -> Op {
    Op::CreatePrim {
        path,
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index,
    }
}

fn set(path: PrimPath, attr: &str, value: Value) -> Op {
    Op::SetValue {
        path,
        attr: attr.to_owned(),
        value: Some(value),
    }
}

/// A document with these layers, the topmost first.
fn document(names: &[&str]) -> Stage {
    let mut stage = Stage::new();
    let mut ops = vec![
        create(p("/photos"), PrimType::FOLDER, None),
        create(p(PHOTO), PrimType::PHOTO, None),
        create(p(&format!("{PHOTO}/layers")), PrimType::FOLDER, None),
    ];
    let all = names.iter().map(|name| layer(name));
    ops.extend(all.map(|path| create(path, PrimType::PHOTO_LAYER, None)));
    edit(&mut stage, ops);
    stage
}

fn clip(stage: &mut Stage, name: &str, to: &str) {
    let to = Value::PrimRef(layer(to));
    edit(stage, vec![set(layer(name), "clip_to", to)]);
}

/// Layer and base, the topmost first: `b>base a>base base floor`.
fn clipping(stage: &Stage) -> String {
    let layers = query::layers(stage, &p(PHOTO));
    let name = |l: query::Layer| match l.clipped {
        Some(base) => format!("{}>{}", l.path.name(), base.name()),
        None => l.path.name().to_owned(),
    };
    layers.into_iter().map(name).collect::<Vec<_>>().join(" ")
}

#[test]
fn what_a_document_and_a_layer_are() {
    let mut stage = document(&["title", "light", "photo"]);
    let photo = p(PHOTO);
    let new = query::photo_info(&stage, &photo).unwrap();
    assert_eq!(
        (new.mode, new.depth, new.size),
        (ColorMode::Rgb, 8, [1920, 1080])
    );
    assert_eq!(new.name, "poster");
    let mask = p("/photos/poster/layers/title/mask");
    let adjust = p("/photos/poster/layers/light/adjust");
    edit(
        &mut stage,
        vec![
            set(photo.clone(), "name", Value::String("海报".into())),
            set(photo.clone(), "width", Value::Int(30000)),
            set(photo.clone(), "origin", Value::Vec2([-40.0, 12.0])),
            set(photo.clone(), "color:mode", Value::Enum("cmyk".into())),
            set(photo.clone(), "color:depth", Value::Int(16)),
            set(layer("title"), "kind", Value::Enum("text".into())),
            set(layer("title"), "fill_opacity", Value::Float(40.0)),
            create(mask.clone(), PrimType::PHOTO_MASK, None),
            set(layer("light"), "kind", Value::Enum("adjustment".into())),
            create(adjust.clone(), PrimType::EFFECT, None),
            set(layer("light"), "visible", Value::Bool(false)),
        ],
    );
    let info = query::photo_info(&stage, &photo).unwrap();
    assert_eq!((info.name.as_str(), info.size), ("海报", [30000, 1080]));
    assert_eq!(
        (info.mode, info.depth, info.origin),
        (ColorMode::Cmyk, 16, [-40, 12])
    );
    let layers = query::layers(&stage, &photo);
    let [title, light, pixels] = &layers[..] else {
        panic!("{layers:?}");
    };
    assert_eq!((title.kind, title.fill_opacity), (LayerKind::Text, 0.4));
    assert_eq!((&title.mask, title.blend.as_str()), (&Some(mask), "normal"));
    assert_eq!((light.visible, &light.adjust), (false, &Some(adjust)));
    assert_eq!((pixels.kind, pixels.visible), (LayerKind::Pixels, true));
    assert_eq!(query::photo_of(&stage, &title.path), Some(photo.clone()));
    assert_eq!(query::photos(&stage), [photo]);
}

/// As Photoshop 27.3.1 (docs/reference/ps/interaction/clipping.md).
#[test]
fn layers_are_clipped_as_in_photoshop() {
    let mut stage = document(&["b", "a", "base", "floor"]);
    clip(&mut stage, "a", "base");
    clip(&mut stage, "b", "base");
    assert_eq!(clipping(&stage), "b>base a>base base floor");
    // PS-CLIP-008 and 009: what gets between them is clipped, too.
    edit(
        &mut stage,
        vec![create(layer("new"), PrimType::PHOTO_LAYER, Some(2))],
    );
    assert_eq!(clipping(&stage), "b>base a>base new>base base floor");
    // PS-CLIP-007: the base above them.
    let up = Op::MovePrim {
        from: layer("base"),
        to: layer("base"),
        index: Some(0),
    };
    edit(&mut stage, vec![up]);
    assert_eq!(clipping(&stage), "base b a new floor");
}

/// (No command writes such a thing; two people at the same time can.)
#[test]
fn what_is_clipped_to_a_clipped_layer_is_clipped_to_its_base() {
    let mut stage = document(&["c", "b", "a", "base"]);
    clip(&mut stage, "a", "base");
    clip(&mut stage, "c", "a");
    assert_eq!(clipping(&stage), "c>base b>base a>base base");
    // Not to itself, nor to one above it.
    clip(&mut stage, "a", "a");
    clip(&mut stage, "c", "gone");
    clip(&mut stage, "b", "c");
    assert_eq!(clipping(&stage), "c b a base");
}

/// PS-CLIP-003, and somebody else painting on one of them meanwhile: they are ordinary layers,
/// and clipped again once the base is back.
#[test]
fn without_their_base_layers_are_not_clipped_until_it_is_back() {
    let mut stage = document(&["b", "a", "base", "floor"]);
    clip(&mut stage, "a", "base");
    clip(&mut stage, "b", "base");
    let author = AuthorId::new("user:one").unwrap();
    stage
        .transact(&author, "delete", |tx| {
            tx.apply(Op::DeletePrim {
                path: layer("base"),
            })
            .map(|_| ())
        })
        .unwrap();
    edit(
        &mut stage,
        vec![set(layer("a"), "name", Value::String("painted".into()))],
    );
    assert_eq!(clipping(&stage), "b a floor");
    stage.undo(&author).unwrap();
    assert_eq!(clipping(&stage), "b>base a>base base floor");
}

#[test]
fn a_layer_of_a_comp_shows_a_document_an_artboard_or_a_layer() {
    let mut stage = document(&["board", "photo"]);
    let inside = p("/photos/poster/layers/board/title");
    edit(
        &mut stage,
        vec![
            set(p(PHOTO), "width", Value::Int(4000)),
            set(layer("board"), "kind", Value::Enum("artboard".into())),
            set(layer("board"), "position", Value::Vec2([100.0, 50.0])),
            set(layer("board"), "board:size", Value::Vec2([800.0, 600.0])),
            create(inside.clone(), PrimType::PHOTO_LAYER, None),
        ],
    );
    let shown = |path: &PrimPath| {
        let shown = query::shown(&stage, path)?;
        assert_eq!(shown.photo.path, p(PHOTO));
        Some((shown.layer, shown.origin, shown.size))
    };
    let canvas = ([0, 0], [4000, 1080]);
    assert_eq!(shown(&p(PHOTO)), Some((None, canvas.0, canvas.1)));
    let board = layer("board");
    assert_eq!(
        shown(&board),
        Some((Some(board.clone()), [100, 50], [800, 600]))
    );
    assert_eq!(
        shown(&inside),
        Some((Some(inside.clone()), canvas.0, canvas.1))
    );
    assert_eq!(shown(&p("/photos")), None);
    // Groups blend with what is below them unless they are told not to.
    let layers = query::layers(&stage, &p(PHOTO));
    assert_eq!(layers[0].blend, "pass_through");
    assert_eq!(query::layers(&stage, &board)[0].path, inside);
}

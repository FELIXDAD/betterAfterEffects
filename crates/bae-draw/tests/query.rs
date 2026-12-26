//! What others ask of a drawing: a layer of a comp or a clip that shows it.

use bae_draw::{look, query};
use bae_model::{AuthorId, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Value};

const FRONT: &str = "/drawings/poster/artboards/front";
const BACK: &str = "/drawings/poster/artboards/back";
const TOP: &str = "/drawings/poster/layers/top";

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn s(text: &str) -> Value {
    Value::String(text.into())
}

fn poster() -> Stage {
    let prims = [
        ("/drawings", PrimType::FOLDER),
        ("/drawings/poster", PrimType::DRAWING),
        ("/drawings/poster/artboards", PrimType::FOLDER),
        (FRONT, PrimType::ARTBOARD),
        (BACK, PrimType::ARTBOARD),
        ("/drawings/poster/layers", PrimType::FOLDER),
        (TOP, PrimType::ART_LAYER),
        ("/drawings/poster/layers/top/a", PrimType::ART_PATH),
        ("/drawings/poster/layers/top/g", PrimType::ART_GROUP),
        ("/drawings/poster/layers/top/g/late", PrimType::ART_PATH),
        ("/drawings/poster/layers/top/g/mask", PrimType::ART_MASK),
        ("/drawings/poster/layers/top/b", PrimType::ART_PATH),
        ("/drawings/poster/layers/top/b/mask", PrimType::ART_MASK),
        ("/drawings/poster/layers/ground", PrimType::ART_LAYER),
    ];
    let (a, g) = (
        "/drawings/poster/layers/top/a",
        "/drawings/poster/layers/top/g",
    );
    let values = [
        ("/drawings/poster", "name", s("海报")),
        ("/drawings/poster", "color:mode", Value::Enum("cmyk".into())),
        (FRONT, "size", Value::Vec2([800.0, 600.0])),
        (BACK, "name", s("Back")),
        (BACK, "size", Value::Vec2([400.0, 500.0])),
        (BACK, "origin", Value::Vec2([900.0, 0.0])),
        (g, "dissolved", Value::Bool(true)),
        (a, "look", s("fill stroke")),
        (a, "fill_x2:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        (a, "fill_k3:opacity", Value::Float(50.0)),
    ];
    let create = prims.map(|(path, prim_type)| Op::CreatePrim {
        path: p(path),
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index: None,
    });
    let set = values.map(|(path, attr, value)| Op::SetValue {
        path: p(path),
        attr: attr.to_owned(),
        value: Some(value),
    });
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::system(), "make", |tx| {
            for op in create.into_iter().chain(set) {
                tx.apply(op)?;
            }
            Ok::<_, ModelError>(())
        })
        .unwrap();
    stage
}

#[test]
fn a_layer_or_clip_shows_a_drawing_an_artboard_or_a_layer() {
    let stage = poster();
    let (drawing, front, back) = (p("/drawings/poster"), p(FRONT), p(BACK));
    assert_eq!(query::drawings(&stage), std::slice::from_ref(&drawing));
    let info = query::drawing_info(&stage, &drawing).unwrap();
    assert_eq!((info.name.as_str(), info.cmyk), ("海报", true));
    let shown = |source: &PrimPath, board: Option<&PrimPath>| {
        let shown = query::shown(&stage, source, board).unwrap();
        assert_eq!(shown.drawing, drawing);
        (shown.artboard.path, shown.artboard.size, shown.layer)
    };
    let (large, small) = ([800.0, 600.0], [400.0, 500.0]);
    // The first artboard, unless it is said.
    assert_eq!(shown(&drawing, None), (front.clone(), large, None));
    assert_eq!(shown(&drawing, Some(&back)), (back.clone(), small, None));
    assert_eq!(shown(&back, Some(&front)), (back.clone(), small, None));
    let layer = p(TOP);
    let of_layer = (front, large, Some(layer.clone()));
    assert_eq!(shown(&layer, Some(&p("/gone"))), of_layer);
    assert_eq!(query::shown(&stage, &p("/drawings"), None), None);
    let back = query::artboard_info(&stage, &back).unwrap();
    assert_eq!((back.name.as_str(), back.origin), ("Back", [900.0, 0.0]));
}

#[test]
fn what_was_put_into_a_group_while_it_was_ungrouped_is_in_its_place() {
    let stage = poster();
    let names = |all: &[PrimPath]| -> Vec<String> {
        let names = all.iter().map(|p| p.name().to_owned());
        names.collect()
    };
    let layers = query::layers(&stage, &p("/drawings/poster"));
    assert_eq!(names(&layers), ["top", "ground"]);
    let art = query::artwork(&stage, &layers[0]);
    assert_eq!(names(&art), ["a", "late", "b"]);
    assert_eq!(query::mask(&stage, &art[0]), None);
    assert!(query::mask(&stage, &art[2]).is_some());
    let of = query::drawing_of(&stage, &art[1]);
    assert_eq!(of, Some(p("/drawings/poster")));
}

#[test]
fn an_item_nobody_put_in_order_is_on_top() {
    let stage = poster();
    let items = |path: &str| look::items(&stage.prim(&p(path)).unwrap());
    let a = items("/drawings/poster/layers/top/a");
    assert_eq!(a, ["fill_k3", "fill_x2", "fill", "stroke"]);
    let b = items("/drawings/poster/layers/top/b");
    assert_eq!(b, ["stroke", "fill"]);
    assert_eq!(items(TOP), ["contents"]);
    assert_eq!(look::attr("fill_k3", "color"), "fill_k3:color");
}

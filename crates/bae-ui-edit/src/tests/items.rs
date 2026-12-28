//! File > New: items without a file.

use bae_model::{PrimType, Value as Of};

use super::*;

/// As large as the sequence, beside what was imported, and clips as others are; what is over the
/// others has their picture.
#[test]
fn new_items_of_the_project() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    for window in [
        "pr.adjustment_layer",
        "pr.black_video",
        "pr.transparent_video",
    ] {
        assert_eq!(b.dialog(window, &[]).as_deref(), Some("item.new"));
    }
    let red = Said::Color([1.0, 0.0, 0.0, 1.0]);
    let wide = [("color", red), ("width", Said::Number(400.0))];
    b.dialog("pr.color_matte", &wide).unwrap();
    let kinds: Vec<_> = {
        let all = b.stage.prims_of(&PrimType::ASSET).iter();
        let own = all.filter(|p| p.as_str().starts_with("/assets/"));
        let said = own.map(|p| {
            let view = b.stage.prim(p).unwrap();
            let word = |attr: &str| view.value(attr).and_then(Of::as_str).unwrap().to_owned();
            let wide = view.value("width").and_then(Of::as_f64).unwrap();
            let color = match view.value("solid_color") {
                Some(Of::Color(c)) => Some(*c),
                _ => None,
            };
            (word("name"), word("kind"), wide, color)
        });
        said.collect()
    };
    let item =
        |name: &str, kind: &str, wide: f64, color| (name.to_owned(), kind.to_owned(), wide, color);
    let mut wanted = vec![
        item("Adjustment Layer", "adjustment", 1920.0, None),
        item("Black Video", "solid", 1920.0, Some([0.0, 0.0, 0.0, 1.0])),
        item("Transparent Video", "solid", 1920.0, Some([0.0; 4])),
        item("Color Matte", "solid", 400.0, Some([1.0, 0.0, 0.0, 1.0])),
    ];
    let mut kinds = kinds;
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    wanted.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(kinds, wanted);

    // The adjustment layer as a clip: five seconds, over the film, without a sound.
    let over = {
        let all = b.stage.prims_of(&PrimType::ASSET).iter();
        let mut own = all.filter(|p| {
            let view = b.stage.prim(p).unwrap();
            view.value("kind").and_then(Of::as_str) == Some("adjustment")
        });
        own.next().unwrap().clone()
    };
    let track = b.track(TrackKind::Video, 2);
    b.run(
        "clip.place",
        json!({"source": over, "at": s(1.0), "video": track}),
    );
    assert_eq!(b.picture()[..2], ["V1 0-4@4", "V2 1-6@0"]);
    let sequence = b.timeline().sequence.path.clone();
    let mut eval = bae_anim::Evaluator::new();
    let now = eval.evaluate_comp(&b.stage, &sequence, s(2.0)).unwrap();
    assert_eq!(now.layers[0].kind, bae_model::LayerKind::Adjustment);
}

/// Edit > Duplicate, Remove Unused, Consolidate Duplicates, and File > New > Sequence From Clip,
/// of what is selected in the project.
#[test]
fn items_of_the_menu_bar() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    let items = |b: &Bench| b.stage.prims_of(&PrimType::ASSET).len();
    let first = items(&b);
    let cut = b.timeline().sequence.path.clone();
    // Nothing is selected: nothing happens.
    b.session.lock().items.clear();
    for id in ["edit.duplicate", "edit.sequence_from_clip"] {
        b.said.clear();
        b.action(id, Value::Null);
        assert!(b.said.is_empty(), "{:?}", b.said);
    }

    let film = PrimPath::new("/film").unwrap();
    b.session.lock().items = vec![film.clone()];
    b.action("edit.duplicate", Value::Null);
    assert_eq!(items(&b), first + 1);
    // The film is in the sequence, its copy is not; whatever else nothing shows goes, too.
    b.action("edit.clean", Value::Null);
    assert!(b.stage.has_prim(&film));
    assert_eq!(b.picture(), ["V1 0-4@4", "A1 0-4@4"]);
    let left = items(&b);
    b.said.clear();
    b.action("edit.clean", Value::Null);
    b.action("edit.clean", json!({"what": "same"}));
    assert!(b.said.is_empty() && items(&b) == left, "{:?}", b.said);

    b.action("edit.sequence_from_clip", Value::Null);
    b.session.lock().sync(&b.stage);
    assert_eq!(b.stage.prims_of(&PrimType::SEQUENCE).len(), 2);
    // It is the one that is open now, and can be copied itself.
    let made = b.session.lock().active.clone().unwrap();
    assert_ne!(made, cut);
    b.session.lock().items = vec![made];
    b.action("edit.duplicate", Value::Null);
    assert_eq!(b.stage.prims_of(&PrimType::SEQUENCE).len(), 3);
}

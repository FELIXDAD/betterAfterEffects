//! What Illustrator's live effects become. `data/effects.txt` is what Illustrator 30.1 copies of
//! rectangles of 80 × 60, filled and with a stroke of 4, each with one effect; only the pictures
//! it made of the effects are left out (one pixel is there of each).

use std::sync::{Arc, LazyLock};

use bae_interop_ai::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLayer, AiLight, Artboard, Artwork, Copied,
    Placing, artwork_layers,
};
use bae_model::{PrimTree, PrimType, Value};
use bae_vector::BlendMode;
use bae_vector::kurbo::Affine;

mod line_ends;

use line_ends::read_native;

/// (A checkout on Windows can change the lines.)
fn sample(text: &str) -> String {
    text.replace("\r\n", "\n")
}

static EFFECTS: LazyLock<String> = LazyLock::new(|| sample(include_str!("data/effects.txt")));

fn layers(data: &str) -> Artwork {
    let copied = read_native(data.as_bytes()).unwrap();
    artwork_layers(&copied, [2000.0, 1000.0], &Placing::default()).unwrap()
}

fn value<'a>(tree: &'a PrimTree, attr: &str) -> &'a Value {
    let a = tree.spec.attrs.get(attr);
    a.and_then(|a| a.value.as_ref())
        .unwrap_or_else(|| panic!("no {attr} in {tree:?}"))
}

fn number(tree: &PrimTree, attr: &str) -> f64 {
    value(tree, attr).as_f64().unwrap()
}

fn child<'a>(tree: &'a PrimTree, name: &str) -> &'a PrimTree {
    let found = tree.children.iter().find(|c| c.name == name);
    found.unwrap_or_else(|| panic!("no {name} in {tree:?}"))
}

fn layer<'a>(art: &'a Artwork, name: &str) -> &'a PrimTree {
    let name = Value::String(name.into());
    let found = art.layers.iter().find(|l| value(l, "name") == &name);
    found.unwrap_or_else(|| panic!("no {name:?}"))
}

/// The names of what is in the shape layer's one path, in order.
fn contents(layer: &PrimTree) -> Vec<&PrimTree> {
    let [group] = child(layer, "contents").children.as_slice() else {
        panic!("{layer:?}")
    };
    child(group, "contents").children.iter().collect()
}

fn operators(layer: &PrimTree) -> Vec<&PrimTree> {
    let mut all = contents(layer);
    all.retain(|c| c.spec.attrs.contains_key("operator"));
    all
}

/// Every object is one layer, a path with its fill and its stroke. No picture of an effect is
/// left, but for a feather and an inner glow: Illustrator's own masks of these.
#[test]
fn objects_stay_what_they_are() {
    let art = layers(&EFFECTS);
    assert_eq!(
        (art.layers.len(), art.images.len(), art.comps.len()),
        (12, 1, 1)
    );
    let feathered = layer(&art, "Adobe Fuzzy Mask");
    assert_eq!(value(feathered, "kind"), &Value::Enum("shape".into()));
    assert_eq!(value(feathered, "track_matte"), &Value::Enum("luma".into()));
    let mask = layer(&art, "Adobe Fuzzy Mask mask");
    assert_eq!(art.images[0].0, mask.name);
    assert_eq!(value(mask, "enabled"), &Value::Bool(false));
    let glowing = layer(&art, "Adobe Inner Glow");
    assert_eq!(value(glowing, "kind"), &Value::Enum("pre_comp".into()));
    let inside = &art.comps[0].1.artwork;
    assert!(
        inside
            .layers
            .iter()
            .any(|l| l.spec.attrs.contains_key("track_matte"))
    );
    let drawn = ["Adobe Roughen", "Adobe Inner Glow", "Adobe Fuzzy Mask mask"];
    for layer in &art.layers {
        if drawn
            .map(|d| Value::String(d.into()))
            .contains(value(layer, "name"))
        {
            continue;
        }
        let kinds = contents(layer);
        let of = |kind: &str| {
            let is = |c: &&&PrimTree| {
                c.spec
                    .prim_type
                    .as_ref()
                    .is_some_and(|t| t.as_str() == kind)
            };
            kinds.iter().filter(is).count()
        };
        assert_eq!(
            (of("Path"), of("Fill"), of("Stroke")),
            (1, 1, 1),
            "{layer:?}"
        );
        let path = kinds.iter().find(|c| c.spec.attrs.contains_key("path"));
        let Value::Bezier(path) = value(path.unwrap(), "path") else {
            panic!("{layer:?}")
        };
        assert_eq!(path.vertices.len(), 4);
    }
}

/// Shadows and glows are layer styles, blurs effects, as strong and as wide as in Illustrator.
#[test]
fn shadows_glows_and_blurs() {
    let art = layers(&EFFECTS);
    let styles = |name: &str| child(layer(&art, name), "layer_styles");
    let shadow = styles("Adobe Drop Shadow");
    assert_eq!(value(shadow, "param:0100"), &Value::Bool(true));
    assert_eq!(value(shadow, "param:0101"), &Value::Int(5));
    assert_eq!(
        value(shadow, "param:0102"),
        &Value::Color([0.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(number(shadow, "param:0103"), 75.0);
    assert_eq!(number(shadow, "param:0105"), 135.0);
    assert!((number(shadow, "param:0106") - 98.0_f64.sqrt()).abs() < 1e-5);
    assert!((number(shadow, "param:0108") - 5.0 * 6.0_f64.sqrt()).abs() < 1e-5);
    // It goes on below its object.
    assert_eq!(value(shadow, "param:0110"), &Value::Bool(false));
    let glow = styles("Adobe Outer Glow");
    assert_eq!(value(glow, "param:0300"), &Value::Bool(true));
    assert_eq!(value(glow, "param:0301"), &Value::Int(11));
    assert!((number(glow, "param:0310") - 8.0 * 6.0_f64.sqrt()).abs() < 1e-5);
    assert_eq!(number(glow, "param:0311"), 100.0);
    let effects = |name: &str| {
        let all = child(layer(&art, name), "effects").children.iter();
        let id = |e: &PrimTree| match value(e, "match_name") {
            Value::String(id) => id.clone(),
            other => panic!("{other:?}"),
        };
        all.map(|e| (id(e), e.clone())).collect::<Vec<_>>()
    };
    // A standard deviation of 1.2: 5 pixels of 300 to the inch.
    let blur = &effects("Adobe PSL Gaussian Blur")[0];
    assert_eq!(blur.0, "ADBE Box Blur2");
    let radius = number(&blur.1, "param:0001");
    let variance = 3.0 * 2.0 * radius / (2.0 * radius + 1.0);
    assert!((variance.sqrt() - 1.2).abs() < 1e-4, "{radius}");
    assert_eq!(value(&blur.1, "param:0004"), &Value::Bool(false));
}

/// What changes the outline is a path operator, where it gives the outline Illustrator's does;
/// what has no equal, or gives another one, is what Illustrator draws, and it is said.
#[test]
fn outlines_change_as_in_illustrator() {
    let art = layers(&EFFECTS);
    let only = |name: &str, token: &str| {
        let all = operators(layer(&art, name));
        assert_eq!(all.len(), 1, "{name}");
        assert_eq!(value(all[0], "operator"), &Value::Enum(token.into()));
        all[0].clone()
    };
    let round = only("Adobe Round Corners", "round_corners");
    assert_eq!(number(&round, "round_corners:radius"), 10.0);
    let ridges = only("Adobe Zigzag", "zig_zag");
    assert_eq!(number(&ridges, "zig_zag:size"), 6.0);
    assert_eq!(number(&ridges, "zig_zag:detail"), 4.0);
    let bloat = only("Adobe Punk and Bloat", "pucker_bloat");
    assert_eq!(number(&bloat, "pucker_bloat:amount"), 40.0);
    let wider = only("Adobe Offset Path", "offset");
    assert_eq!(number(&wider, "offset:amount"), 8.0);
    assert_eq!(number(&wider, "offset:line_join"), 2.0);
    let again = only("Adobe Transform", "repeater");
    assert_eq!(number(&again, "repeater:copies"), 4.0);
    assert_eq!(
        value(&again, "repeater:position"),
        &Value::Vec2([20.0, -10.0])
    );
    // It repeats what is painted.
    let last = contents(layer(&art, "Adobe Transform"))
        .pop()
        .unwrap()
        .clone();
    assert_eq!(last, again);
    let said = |art: &Artwork, what: &str| art.warnings.iter().any(|w| w.contains(what));
    assert!(said(&art, "Roughen"), "{:?}", art.warnings);
    // A radius that is not the one Illustrator drew with.
    let other = layers(&EFFECTS.replace("10 /Real (radius) ,", "14 /Real (radius) ,"));
    let round = layer(&other, "Adobe Round Corners");
    assert!(operators(round).is_empty());
    assert!(said(&other, "changes the outline"), "{:?}", other.warnings);
}

/// Taken apart, and in the middle of a group, an object keeps its effect: the group is a comp.
#[test]
fn effects_stay_in_groups() {
    let grouped = EFFECTS.replacen("0 Xw\n", "0 Xw\nu\n", 1).replacen(
        "\nLB\n",
        "\nU\n%_/XMLUID : (All) ; (AI10_ArtUID) ,\n9 () XW\nLB\n",
        1,
    );
    let art = layers(&grouped);
    assert_eq!(art.layers.len(), 1);
    assert_eq!(
        value(&art.layers[0], "kind"),
        &Value::Enum("pre_comp".into())
    );
    let inside = &art.comps[0].1.artwork;
    child(layer(inside, "Adobe Drop Shadow"), "layer_styles");
    let flat = Placing {
        flat: true,
        ..Placing::default()
    };
    let copied = read_native(grouped.as_bytes()).unwrap();
    let art = artwork_layers(&copied, [2000.0, 1000.0], &flat).unwrap();
    assert!(art.comps.is_empty());
    child(layer(&art, "Adobe Drop Shadow"), "layer_styles");
}

/// `data/effects_together.txt`: copies that turn and shrink, several effects on one object, on a
/// group, on one object of a group, on a compound path; an object that also multiplies.
static TOGETHER: LazyLock<String> =
    LazyLock::new(|| sample(include_str!("data/effects_together.txt")));

#[test]
fn copies_turn_and_shrink_as_in_illustrator() {
    let art = layers(&TOGETHER);
    let repeater = |art: &Artwork, name: &str| {
        let all = operators(layer(art, name));
        assert_eq!(all.len(), 1, "{name}");
        assert_eq!(value(all[0], "operator"), &Value::Enum("repeater".into()));
        all[0].clone()
    };
    // Around the middle, against the clock.
    let turn = repeater(&art, "turn");
    assert_eq!(number(&turn, "repeater:copies"), 4.0);
    assert!((number(&turn, "repeater:rotation") + 20.0).abs() < 1e-6);
    let Value::Vec2(around) = value(&turn, "repeater:anchor_point") else {
        panic!("{turn:?}")
    };
    assert!(around.iter().all(|v| v.abs() < 1e-6), "{around:?}");
    // Moved, turned and made smaller around a corner: around the one point that stays. The
    // strokes of the copies are smaller, too: where they are to stay it is what Illustrator draws.
    assert!(operators(layer(&art, "corner")).is_empty());
    let smaller = TOGETHER.replace("0 /Bool (scaleLines) ,", "1 /Bool (scaleLines) ,");
    let corner = repeater(&layers(&smaller), "corner");
    assert_eq!(value(&corner, "repeater:scale"), &Value::Vec2([80.0; 2]));
    assert_eq!(value(&corner, "repeater:position"), &Value::Vec2([0.0; 2]));
    // Without copies it is moved itself.
    let once = layer(&art, "once");
    assert!(operators(once).is_empty());
    let paths = contents(once);
    let path = paths.iter().find(|c| c.spec.attrs.contains_key("path"));
    let Value::Bezier(path) = value(path.unwrap(), "path") else {
        panic!("{once:?}")
    };
    let side = |i: usize, k: usize| {
        let (a, b) = (path.vertices[i], path.vertices[k]);
        (a[0] - b[0]).hypot(a[1] - b[1])
    };
    assert!((side(0, 1) - 48.0).abs() < 1e-3 && (side(1, 2) - 64.0).abs() < 1e-3);
}

#[test]
fn effects_go_together() {
    let art = layers(&TOGETHER);
    let shaded = |layer: &PrimTree| layer.children.iter().any(|c| c.name == "layer_styles");
    // The corners are round, then it throws a shadow.
    let round = layer(&art, "round then shadow");
    assert_eq!(operators(round).len(), 1);
    assert!(shaded(round));
    // Of a group: one shadow of all of it.
    let group = layer(&art, "group");
    assert!(shaded(group));
    assert_eq!(value(group, "kind"), &Value::Enum("shape".into()));
    // Of one object of a group: the group is a comp.
    let outer = layer(&art, "outer");
    assert_eq!(value(outer, "kind"), &Value::Enum("pre_comp".into()));
    let inside = &art.comps.iter().find(|(l, _)| *l == outer.name).unwrap().1;
    let inside = &inside.artwork.layers;
    assert_eq!(inside.len(), 2);
    assert!(shaded(&inside[0]) && !shaded(&inside[1]));
    // A compound path keeps its hole.
    let ring = layer(&art, "ring");
    let paths = contents(ring);
    let count = |attr: &str| {
        paths
            .iter()
            .filter(|c| c.spec.attrs.contains_key(attr))
            .count()
    };
    assert_eq!((count("path"), count("operator")), (2, 1));
    assert!(shaded(ring));
    // The object and its shadow are half there, and multiply.
    let half = layer(&art, "half");
    assert_eq!(number(half, "transform:opacity"), 50.0);
    assert_eq!(value(half, "blend_mode"), &Value::Enum("multiply".into()));
    assert!(shaded(half));
    for name in ["star round", "star offset"] {
        assert_eq!(operators(layer(&art, name)).len(), 1, "{name}");
    }
    // What a layer cannot do in this order is there as Illustrator draws it.
    assert!(
        art.warnings
            .iter()
            .any(|w| w.contains("together with others"))
    );
    assert!(!art.images.is_empty() || !art.comps.is_empty());
}

/// On an image that is scaled: a blur is done on its own pixels, a shadow falls after that.
#[test]
fn effects_on_scaled_images() {
    let mut image = AiImage {
        name: Some("Ball".into()),
        size: [80, 60],
        pixels: Some(Arc::new(vec![255; 80 * 60 * 4])),
        file: None,
        to_board: Affine::IDENTITY,
        opacity: 1.0,
        blend: BlendMode::Normal,
        hidden: false,
        clips: Vec::new(),
        tile: None,
        blends: false,
    };
    let effects = vec![
        AiEffect::Blur { blur: 4.0 },
        AiEffect::Shadow {
            offset: [0.0, 6.0],
            blur: 2.0,
            light: AiLight {
                color: [0.0; 3],
                opacity: 0.75,
                blend: BlendMode::Multiply,
            },
        },
    ];
    let mut settings = |to_board: Affine| {
        image.to_board = to_board;
        let mut group = AiGroup::new(None);
        group.effects.clone_from(&effects);
        group.items.push(AiItem::Image(image.clone()));
        let mut objects = AiLayer::new("Layer");
        objects.items.push(AiItem::Group(group));
        let mut board = Artboard::new("", [100.0, 100.0]);
        board.layers.push(objects);
        let copied = Copied {
            title: String::new(),
            doc: AiDocument {
                artboards: vec![board],
                ..AiDocument::default()
            },
            boards: Vec::new(),
        };
        let art = artwork_layers(&copied, [100.0, 100.0], &Placing::default()).unwrap();
        let ball = layer(&art, "Ball");
        let styles = child(ball, "layer_styles");
        let shadow = ["param:0105", "param:0106", "param:0108"].map(|p| number(styles, p));
        let blur = &child(ball, "effects").children[0];
        (shadow, number(blur, "param:0001"))
    };
    let (shadow, blur) = settings(Affine::IDENTITY);
    assert_eq!(shadow[..2], [90.0, 6.0]);
    let (turned, twice) = settings(Affine::rotate(0.5) * Affine::scale(0.5));
    assert_eq!(turned, shadow);
    let wide = |radius: f64| 2.0 * radius + 1.0;
    assert!(
        (wide(twice) / wide(blur) - 2.0).abs() < 0.05,
        "{blur} {twice}"
    );
}

/// A look names its gradient only; where that lies is said where Illustrator draws it. So it is
/// a gradient still, with an effect or without.
#[test]
fn gradients_in_looks() {
    let square = |c: &str| {
        let points = ["0 0 m", "100 0 L", "100 100 L", "0 100 L", "0 0 L"];
        points.map(|p| format!("{c}{p}")).join("|")
    };
    let shadow = "/BasicFilter :|(Adobe Drop Shadow) 1 0 /Filter ,|1 /Visible ,|\
        /Dictionary : /NotRecorded ,|5 /Real (blur) ,|1 /Int (blnd) ,|1 /Bool (usePSLBlur) ,|\
        100 /Real (dark) ,|7 /Real (horz) ,|1 /Bool (pair) ,|7 /Real (vert) ,|0.75 /Real (opac) ,|\
        0 /Int (csrc) ,|; /Dict ;| /Part ,|";
    for effect in ["", shadow] {
        let data = format!(
            "%!PS-Adobe-3.0|%%BeginSetup|%AI5_BeginGradient: (Fade)|(Fade) 0 2 Bd|[|\
             0 0 0 0 1 0 0 2 1 6 50 0 %_BS|0 0 0 0 0 0 1 2 0 6 50 100 %_BS|BD|%AI5_EndGradient|\
             /KnownStyle :|(Look) /Name ,|/ActiveStyle :|/CompoundFilter :|\
             (Chain Style Filter) 0 0 /Filter ,|1 /Visible ,|/CompoundFilter :|\
             (Stack Style Filter) 0 0 /Filter ,|1 /Visible ,|/BasicFilter :|\
             (Fill Style Filter) 0 0 /Filter ,|1 /Visible ,|/Dictionary : /NotRecorded ,|\
             /FillStyle : 0 O|0 1 0 0 0 Xy|0 1 Xd|Bb|2 (Fade) 0 0 0 1 1 0 0 1 0 0 1 Bg|0 BB|\
             /Def ;| (FillStyle) ,|; /Dict ;| /Part ,|;| /Part ,|{effect};||/Execution ;| /Def ;|\
             %%EndSetup|%AI5_BeginLayer|1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb|(Art) Ln|0 A|0 Xw|\
             u|0 1 0 0 0 Xy|{}|Bb|1 (Fade) 0 0 0 1 1 0 0 1 0 0 1 Bg|100 0 0 -100 0 50 Bm|f|0 BB|U|\
             0 0 Xd|6 () XW|{}|%_n|1 (Look) XW|LB|%AI5_EndLayer--|%%Trailer|",
            square(""),
            square("%_")
        );
        let art = layers(&data.replace('|', "\r"));
        let [layer] = art.layers.as_slice() else {
            panic!("{art:?}")
        };
        let fill = contents(layer)[1];
        assert_eq!(
            fill.spec.prim_type,
            Some(PrimType::GRADIENT_FILL),
            "{fill:?}"
        );
        let styles = layer.children.iter().find(|c| c.name == "layer_styles");
        assert_eq!(styles.is_some(), !effect.is_empty(), "{layer:?}");
    }
}

/// `data/masks.txt`: a rectangle that fades out by a gradient in its opacity mask, and a group
/// seen through a circle. Each has its mask as a luma matte.
#[test]
fn opacity_masks_are_mattes() {
    let masks = sample(include_str!("data/masks.txt"));
    let art = layers(&masks);
    assert_eq!(art.layers.len(), 4);
    for name in ["shown", "pair"] {
        let masked = layer(&art, name);
        assert_eq!(value(masked, "track_matte"), &Value::Enum("luma".into()));
        let matte = layer(&art, &format!("{name} mask"));
        assert_eq!(value(matte, "enabled"), &Value::Bool(false));
        let Value::PrimRef(path) = value(masked, "track_matte_layer") else {
            panic!("{masked:?}")
        };
        assert_eq!(path.name(), matte.name);
        // Right above it.
        let at = |tree: &PrimTree| art.layers.iter().position(|l| l.name == tree.name);
        assert_eq!(at(matte).map(|i| i + 1), at(masked));
    }
    assert!(art.warnings.is_empty(), "{:?}", art.warnings);
    let inverted = masks.replace("0 /Bool (Inverted) ,", "1 /Bool (Inverted) ,");
    let art = layers(&inverted);
    let kind = value(layer(&art, "pair"), "track_matte");
    assert_eq!(kind, &Value::Enum("luma_inverted".into()));
    // Turned off it is not there.
    let off = masks.replace("0 /Bool (Disabled) ,", "1 /Bool (Disabled) ,");
    assert_eq!(layers(&off).layers.len(), 2);
    // One that lets through what is beside it has a white ground; inverted, only the PDF knows.
    let open = masks.replace("1 /Bool (Clipping) ,", "0 /Bool (Clipping) ,");
    fn paths(tree: &PrimTree) -> usize {
        let own = usize::from(tree.spec.attrs.contains_key("path"));
        own + tree.children.iter().map(paths).sum::<usize>()
    }
    let ground = |art: &Artwork, mask: &str| paths(layer(art, mask));
    for mask in ["pair mask", "shown mask"] {
        let (open, clips) = (layers(&open), layers(&masks));
        assert_eq!(ground(&open, mask), ground(&clips, mask) + 1);
    }
    let open = open.replace("0 /Bool (Inverted) ,", "1 /Bool (Inverted) ,");
    assert_eq!(read_native(open.as_bytes()).unwrap_err(), "an opacity mask");
    // Saved once more its settings come after what is drawn.
    let settings = "%_1 /Bool (Clipping) ,\n%_0 /Bool (Inverted) ,\n%_0 /Bool (Disabled) ,\n";
    let end = "%_; (AI9_Mask) ,";
    let after = masks.replace(settings, "");
    let after = after.replace(end, &format!("{settings}{end}"));
    assert_eq!(layers(&after).layers, layers(&masks).layers);
    assert_ne!(after, masks);
}

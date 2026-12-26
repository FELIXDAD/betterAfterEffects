//! Data as Illustrator 30.4 writes them (docs/spec/draw-model.md §9), shortened.

use super::*;

const HEAD: &str = "%!PS-Adobe-3.0 \n%%BeginSetup\n%%EndSetup\n";
const LAYER: &str = "%AI5_BeginLayer\n1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb\n(Art) Ln\n0 AE\n%_/ArtDictionary :\n%_/XMLUID : (Art) ; (AI10_ArtUID) ,\n%_;\n%_\n0 A\n0 Xw\n";
const END: &str = "LB\n%AI5_EndLayer--\n%%PageTrailer\n%%EOF\n";

fn named(name: &str) -> String {
    format!("%_/ArtDictionary :\n%_/XMLUID : ({name}) ; (AI10_ArtUID) ,\n%_;\n%_\n")
}

fn square(name: &str) -> String {
    let named = named(name);
    format!("4 As\n0 O\n0 0 0 0 1 0 0 Xa\n0 0 m\n9 0 L\n9 9 L\n0 0 L\nf\n{named}")
}

fn commented(text: &str) -> String {
    let lines = text.lines().map(|l| match l.starts_with("%_") {
        true => format!("{l}\n"),
        false => format!("%_{l}\n"),
    });
    lines.collect()
}

fn read(art: &str) -> (String, Parts) {
    let data = [HEAD, LAYER, art, END].concat();
    // (Lines end with CR alone on a Mac.)
    let data = data.replace('\n', "\r");
    let parts = cut(data.as_bytes()).expect("it is as it should be");
    (data, parts)
}

/// All pieces in a row are the data again.
fn whole(data: &str, parts: &Parts) {
    let mut at = parts.head.end;
    assert_eq!(parts.head.start, 0);
    for layer in &parts.layers {
        assert_eq!(layer.all.start, at);
        at = layer.all.end;
        inside(layer);
    }
    assert_eq!((parts.tail.start, parts.tail.end), (at, data.len()));
}

fn inside(part: &Part) {
    let mut at = part.inside.start;
    for one in &part.parts {
        assert_eq!(one.all.start, at, "{:?}", part.kind);
        at = one.all.end;
        inside(one);
    }
    assert!(at <= part.inside.end && part.inside.end <= part.about.start.max(part.inside.end));
    assert!(part.all.start <= part.inside.start && part.about.end <= part.all.end);
}

fn kinds(parts: &[Part]) -> String {
    let one = |p: &Part| {
        let own = match p.own.is_empty() {
            true => String::new(),
            false => format!("<{}>", kinds(&p.own)),
        };
        match p.parts.is_empty() {
            true => format!("{:?}{own}", p.kind),
            false => format!("{:?}{own}({})", p.kind, kinds(&p.parts)),
        }
    };
    parts.iter().map(one).collect::<Vec<_>>().join(" ")
}

#[test]
fn groups_and_what_is_said_after_them() {
    let group = format!(
        "0 Ae\nu\n{}{}U\n{}1 0.6 0 2 0 Xy\n0 0 Xd\n6 () XW\n",
        square("a"),
        square("b"),
        named("g")
    );
    // The opacity after the last one is the layer's.
    let art = format!("{group}{}0 0.7 0 2 0 Xy\n0 0 Xd\n7 () XW\n", square("c"));
    let (data, parts) = read(&art);
    whole(&data, &parts);
    let layer = &parts.layers[0];
    assert_eq!(kinds(&layer.parts), "Group(Path Path) Path");
    let text = |r: &Range<usize>| data[r.clone()].replace('\r', "\n");
    assert_eq!(text(&layer.parts[0].all), group);
    assert_eq!(text(&layer.parts[1].all), square("c"));
    assert!(text(&layer.about).starts_with("0 0.7 0 2 0 Xy\n"));
}

#[test]
fn what_is_drawn_twice_is_one_object() {
    let drawn = format!(
        "0 Ae\nu\n{}{}U\n0 0 Xd\n6 () XW\n",
        square("x"),
        square("y")
    );
    let styled = format!("{drawn}{}1 (Glow) XW\n", commented(&square("own")));
    let source = format!("0 Ae\nu\n{}{}U\n9 () XW\n", square("from"), square("to"));
    let plugin = format!(
        "{}0 Ap\n0 A\n{drawn}0 Ae\n(Adobe Path Blends) 1 0 92 XP\n%4443\n%00\n{}9 () XW\n",
        commented(&source),
        named("blend")
    );
    let (data, parts) = read(&[square("a"), styled, plugin, square("z")].concat());
    whole(&data, &parts);
    assert_eq!(
        kinds(&parts.layers[0].parts),
        "Path Styled<Path>(Group(Path Path)) Plugin<Group(Path Path)>(Group(Path Path)) Path"
    );
}

#[test]
fn texts_pictures_and_masks() {
    let text = "/AI11Text :\n0 /FreeUndo ,\n0 /StoryIndex ,\n/Art :\nX=\n4 As\n0 0 m\n9 9 L\nn\nX+\n; /ConfiningPath ,\n;\n\n";
    let text = format!("{text}{}0 0 Xd\n6 () XW\n", named("text"));
    // (Lines that end an object, among the pixels.)
    let pixels = "f\nU\n%AI5_EndRaster\n";
    let picture = format!(
        "%AI5_File:\n%AI5_BeginRaster\n() 1 XG\n%%BeginData: {}\nXI\n{pixels}\n%%EndData\nXH\n%AI5_EndRaster\nN\n{}",
        pixels.len() + 3,
        named("picture")
    );
    let mask = commented(&square("light"));
    let masked = format!(
        "0 Ae\nu\n{}U\n%_/ArtDictionary :\n%_/Mask :\n%_1 /Bool (Clipping) ,\n%_X=\n{mask}%_X+\n%_ ,\n%_; (AI9_Mask) ,\n%_/Binary : /ASCII85Decode ,\n%_;ab\n%;~>\n%_; (Other) ,\n%_/XMLUID : (m) ; (AI10_ArtUID) ,\n%_;\n%_\n9 () XW\n",
        square("a")
    );
    let symbol =
        "/SymbolInstance :\n(Dot)  /SymbolRef ,\n1 0 0 -1 5 5 /RTransformMatrix\n;\n\n9 () XW\n";
    let (data, parts) = read(&[&text, &picture, &masked, symbol].concat());
    whole(&data, &parts);
    let all = &parts.layers[0].parts;
    assert_eq!(kinds(all), "Text Raster Group(Path) Symbol");
    let mask = all[2].mask.as_ref().unwrap();
    assert!(mask.clipping && !mask.inverted && !mask.disabled);
    assert_eq!(kinds(&mask.parts), "Path");
}

#[test]
fn layers_in_layers() {
    let inner = [LAYER, &square("a"), "LB\n%AI5_EndLayer--\n"].concat();
    let (data, parts) = read(&[square("below"), inner, square("above")].concat());
    whole(&data, &parts);
    assert_eq!(kinds(&parts.layers), "Layer(Path Layer(Path) Path)");
}

#[test]
fn what_is_not_as_it_should_be_is_not_cut() {
    let cut = |art: &str| cut([HEAD, LAYER, art, END].concat().as_bytes());
    assert!(cut("u\n").is_none());
    assert!(cut("U\n").is_some(), "nothing is open that it could end");
    assert!(cut("/AI11Text :\n").is_none());
    assert!(super::cut(b"%!PS-Adobe-3.0\n").is_none());
}

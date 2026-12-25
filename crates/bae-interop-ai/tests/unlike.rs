//! What Illustrator's own data have that is not here as it is there: said, with the object's
//! name.

use bae_interop_ai::{AiDocument, AiItem, Artwork, Difference, Placing, Unlike, artwork_layers};
use bae_vector::Brush;

mod line_ends;

use line_ends::read_native;

/// A layer of Illustrator's own data that draws `art`; `setup` is before it.
fn native(setup: &str, art: &str) -> Vec<u8> {
    format!(
        "%!PS-Adobe-3.0\r%%BeginSetup\r{setup}\r%%EndSetup\r%AI5_BeginLayer\r\
         1 1 1 1 0 0 1 0 79 128 255 0 50 0 Lb\r(Art) Ln\r0 A\r0 Xw\r{art}\rLB\r\
         %AI5_EndLayer--\r%%Trailer\r"
    )
    .replace('|', "\r")
    .into_bytes()
}

fn read(setup: &str, art: &str) -> (AiDocument, Artwork) {
    let copied = read_native(&native(setup, art)).unwrap();
    let art = artwork_layers(&copied, [500.0, 500.0], &Placing::default()).unwrap();
    (copied.doc, art)
}

fn unlike(what: Difference, object: &str) -> Unlike {
    Unlike {
        what,
        object: Some(object.into()),
    }
}

const SQUARE: &str = "0 0 m|0 100 L|100 100 L|100 0 L|0 0 L";
const RED: &str = "0 0 0 0 1 0 0 Xa|0 1 0 0 0 Xy";

fn named(name: &str) -> String {
    format!("%_/ArtDictionary :|%_/XMLUID : ({name}) ; (AI10_ArtUID) ,|%_;|%_")
}

#[test]
fn plain_artwork_is_as_it_is() {
    let group = format!("{RED}|u|{SQUARE}|f|U|{}|9 () XW", named("All"));
    let (doc, art) = read("", &group);
    assert!(doc.unlike.is_empty() && art.unlike.is_empty());
}

/// Illustrator says in every document how much smaller than drawn it is kept.
#[test]
fn documents_kept_at_a_tenth() {
    let art = format!("{RED}|{SQUARE}|f|{}", named("Square"));
    let of = |scale: &str| {
        let (doc, art) = read(&format!("%AI24_LargeCanvasScale: {scale}"), &art);
        assert_eq!(doc.unlike, art.unlike);
        doc.unlike
    };
    assert!(of("1").is_empty());
    let whole = Unlike {
        what: Difference::LargeCanvas,
        object: None,
    };
    assert_eq!(of("10"), [whole]);
}

/// Blending in a group reaches what is below the group only in Illustrator; where nothing is
/// there, or the group is isolated, it is the same.
#[test]
fn blending_inside_groups() {
    let below = format!("{RED}|{SQUARE}|f");
    let group = |look: &str| {
        format!(
            "u|0 1 0 0 0 Xy|5 5 m|5 15 L|15 15 L|f|1 1 0 0 0 Xy|10 10 m|10 20 L|20 20 L|f|{}|U|\
             {}|{look}|0 0 Xd|6 () XW",
            named("Shade"),
            named("Card")
        )
    };
    let plain = group("0 1 0 2 0 Xy");
    let (_, art) = read("", &format!("{below}|{plain}"));
    assert_eq!(art.unlike, [unlike(Difference::GroupBlending, "Shade")]);
    assert!(read("", &plain).1.unlike.is_empty());
    // Black multiplied is black as ever; nor does it matter where all below it in the group is
    // opaque.
    let black = format!(
        "{below}|{}",
        plain.replace("|10 10 m", "|0 0 0 1 0 0 0 Xa|10 10 m")
    );
    assert!(read("", &black).1.unlike.is_empty());
    let covered = plain.replace("5 5 m|5 15 L|15 15 L", "5 5 m|5 95 L|95 95 L|95 5 L|5 5 L");
    assert!(read("", &format!("{below}|{covered}")).1.unlike.is_empty());
    let isolated = group("0 1 1 2 0 Xy");
    assert!(read("", &format!("{below}|{isolated}")).1.unlike.is_empty());
    let knockout = group("0 1 1 1 0 Xy");
    let (_, art) = read("", &format!("{below}|{knockout}"));
    assert_eq!(art.unlike, [unlike(Difference::Knockout, "Card")]);
    // Opaque things hide each other in any group.
    let opaque = knockout.replace("1 1 0 0 0 Xy", "0 1 0 0 0 Xy");
    assert!(read("", &opaque).1.unlike.is_empty());
}

/// A mask is left out only where there are images: those the PDF does not have.
#[test]
fn masks_beside_images_and_grey_images_with_a_color() {
    let image = |color: &str| {
        format!(
            "%AI5_BeginRaster|() 1 XG|{color}|[ 1 0 0 1 0 0 ] 0 0 2 1 2 1 8 1 0 0|\
             %%BeginData: 5|XI|\u{0}\u{7f}|%%EndData|XH|%AI5_EndRaster|N"
        )
    };
    let masked = format!(
        "{RED}|{SQUARE}|f|%_/ArtDictionary :|%_/XMLUID : (Photo) ; (AI10_ArtUID) ,|%_/Mask :|\
         %_0 /Bool (Clipping) ,|%_1 /Bool (Inverted) ,|%_0 /Bool (Disabled) ,|%_X=|%_0 0 m|\
         %_5 5 L|%_f|%_X+|%_ (Art) ,|%_; (AI9_Mask) ,|%_;"
    );
    let (doc, art) = read("", &format!("{}|{masked}", image("1 0 0.2 /DeviceRGB XC")));
    assert_eq!(art.unlike, [unlike(Difference::OpacityMask, "Photo")]);
    let images = doc.artboards[0].layers[0].items.iter();
    let mut pixels = images.filter_map(|i| match i {
        AiItem::Image(i) => i.pixels.clone(),
        _ => None,
    });
    // Black is the colour, white stays white.
    let pixels = pixels.next_back().unwrap();
    assert_eq!(pixels[..3], [255, 0, 51]);
    assert_eq!(pixels[4..7], [255, 127, 153]);
    let alone = read_native(&native("", &masked)).unwrap_err();
    assert_eq!(alone, "an opacity mask");
}

/// A pattern that is not there is grey.
#[test]
fn patterns_that_are_not_there() {
    let art = format!(
        "(Dots) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|0 1 0 0 0 Xy|{SQUARE}|f|{}",
        named("Cloth")
    );
    assert_eq!(
        read("", &art).1.unlike,
        [unlike(Difference::Pattern, "Cloth")]
    );
}

/// What blends in a pattern blends with what is below the pattern in Illustrator, unless the
/// pattern has a ground of its own.
#[test]
fn blending_inside_patterns() {
    let art = |ground: &str, below: &str| {
        let pattern = format!(
            "%AI3_BeginPattern: (Dots)|(Dots) 0 0 20 20|{ground}%_1 1 0 0 0 Xy|\
             %_1 0 0 0 1 0 0 Xa|%_5 5 m|%_5 15 L|%_15 15 L|%_f|E|%AI3_EndPattern"
        );
        let end = if below.starts_with('u') { "|U" } else { "" };
        let filled = format!(
            "{below}|(Dots) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|0 1 0 0 0 Xy|{SQUARE}|f|{}{end}",
            named("Cloth")
        );
        let mut copied = read_native(&native(&pattern, &filled)).unwrap();
        // As the application does, before anything is made of them.
        copied.fill_patterns(&mut |_, [w, h]| Some(vec![0; (w * h * 4) as usize]));
        let art = artwork_layers(&copied, [500.0, 500.0], &Placing::default()).unwrap();
        art.unlike
    };
    let below = format!("{RED}|{SQUARE}|f");
    let told = [unlike(Difference::PatternBlending, "Cloth")];
    assert_eq!(art("", &below), told);
    assert_eq!(art("", ""), []);
    let ground =
        "%_0 1 0 1 1 1 1 Xa|%_0 1 0 0 0 Xy|%_0 0 m|%_0 20 L|%_20 20 L|%_20 0 L|%_0 0 L|%_f|";
    assert_eq!(art(ground, &below), []);
    // A colour under it in the same object, as graphic styles have, becomes a part of it; not
    // another shape.
    assert_eq!(art("", &format!("u|{below}")), []);
    let other = below.replace("100 100 L", "100 90 L");
    assert_eq!(art("", &format!("u|{other}")), told);
}

fn ascii85(data: &[u8]) -> String {
    let mut out = String::from("%");
    for chunk in data.chunks(4) {
        let mut four = [0; 4];
        four[..chunk.len()].copy_from_slice(chunk);
        let mut n = u32::from_be_bytes(four);
        let mut five = [0; 5];
        for d in five.iter_mut().rev() {
            *d = (n % 85) as u8 + b'!';
            n /= 85;
        }
        out.extend(five[..=chunk.len()].iter().map(|b| char::from(*b)));
    }
    out + "~>"
}

/// The text engine's data; `{…}` is one of its strings.
fn engine(text: &str) -> Vec<u8> {
    let mut data = Vec::new();
    for (i, part) in text.split(['{', '}']).enumerate() {
        if i % 2 == 0 {
            data.extend_from_slice(part.as_bytes());
            continue;
        }
        data.extend([b'(', 0xFE, 0xFF]);
        for b in part.encode_utf16().flat_map(u16::to_be_bytes) {
            if matches!(b, b'(' | b')' | b'\\') {
                data.push(b'\\');
            }
            data.push(b);
        }
        data.push(b')');
    }
    data
}

/// What of the text settings is seen, but not read.
#[test]
fn settings_of_texts() {
    use Difference::*;
    let point = "<< /0 << /0 [ 0.0 0.0 ] /2 << /2 [ 1.0 0.0 0.0 1.0 0.0 0.0 ] >> >> >>";
    let corners = "0.0 0.0 200.0 0.0 200.0 100.0 0.0 100.0";
    let area = |points: &str, more: &str| {
        format!("<< /0 << /1 << /0 [ {points} ] >> /2 << /0 1 {more} >> >> >>")
    };
    let frames = [
        point.to_owned(),
        area(corners, ""),
        area(corners, "/4 2"),
        area("100.0 0.0 200.0 50.0 100.0 100.0 0.0 50.0", ""),
    ];
    // A text's words, its frame, its characters' and its paragraphs' settings.
    let texts = [
        ("Plain", 0, "/1 20.0 /10 0.0 /15 0 /18 true /23 false", ""),
        ("Turned", 0, "/10 40.0", ""),
        ("Lined", 0, "/16 1", ""),
        ("Fine", 0, "/23 true", ""),
        ("Heavy", 0, "/0 1", ""),
        ("Tab\tbed", 0, "/1 20.0", ""),
        ("Listed", 0, "/1 20.0", "/36 0"),
        ("Boxed", 1, "/1 20.0", ""),
        ("Columns", 2, "/1 20.0", ""),
        (
            "Dotted",
            0,
            "/53 << /5 {Dots} /0 << /0 0 /1 [ 1.0 0.0 ] >> >>",
            "",
        ),
        (
            "Black",
            0,
            "/53 << /5 {Ink} /0 << /0 0 /1 [ 1.0 0.0 ] >> >>",
            "",
        ),
        (
            "Grey",
            0,
            "/53 << /5 {Dots} /0 << /0 0 /1 [ 1.0 0.5 ] >> >>",
            "",
        ),
        ("Round", 3, "/1 20.0", ""),
    ];
    let mut data = String::from(
        " /0 << /1 << /0 [ << /0 << /0 << /0 {ArialMT} >> >> >> \
         << /0 << /0 << /0 {Bahnschrift} /4 [ 45875200 6553600 ] >> >> >> ] >> \
         /5 << /0 [ << /0 << /6 << /0 0 /1 12.0 /6 1.0 /7 1.0 >> >> >> ] >> \
         /6 << /0 [ << /0 << /5 << /0 0 >> >> >> ] >> /8 << /0 [ ",
    );
    data += &frames.join(" ");
    data += " ] >> >> /1 << /1 [";
    for (text, frame, style, paragraph) in &texts {
        let length = text.len() + 1;
        data += &format!(
            " << /0 << /0 {{{text}\r}} \
             /5 << /0 [ << /0 << /0 << /5 << /0 0 {paragraph} >> >> >> /1 {length} >> ] >> \
             /6 << /0 [ << /0 << /0 << /5 0 /6 << {style} >> >> >> /1 {length} >> ] >> >> \
             /1 << /0 [ << /0 {frame} >> ] >> >>"
        );
    }
    data += " ] >>";
    let setup = format!(
        "/KnownStyle :|(Dots) /Name ,|/SimpleStyle :|0 O|\
         (Bars) 0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p|0 1 Xd|/Paint ;| /Def ;|\
         /KnownStyle :|(Ink) /Name ,|/SimpleStyle :|0 O|0 g|0 1 Xd|/Paint ;| /Def ;|\
         %_/AI11TextDocument : /ASCII85Decode ,|{}|0 0 /RulerOrigin ,",
        ascii85(&engine(&data))
    );
    let art: Vec<String> = (0..texts.len())
        .map(|i| format!("/AI11Text :|0 /FrameIndex ,|{i} /StoryIndex ,|;|0 () XW"))
        .collect();
    let (doc, _) = read(&setup, &art.join("|"));
    let mut found = doc.unlike;
    found.sort();
    let mut expected = [
        unlike(TextTurned, "Turned"),
        unlike(TextLines, "Lined"),
        unlike(TextFeatures, "Fine"),
        unlike(TextAxes, "Heavy"),
        unlike(TextTabs, "Tab\tbed"),
        unlike(TextList, "Listed"),
        unlike(TextColumns, "Columns"),
        unlike(TextPattern, "Dotted"),
        unlike(TextShape, "Round"),
    ];
    expected.sort();
    assert_eq!(found, expected);
    // A variable font has a name where it is on its axes; without one it is as it comes.
    let copied = read_native(&native(&setup, &art.join("|"))).unwrap();
    let placed = |name: Option<&str>| {
        let (mut copied, mut asked) = (copied.clone(), Vec::new());
        copied.place_on_axes(&mut |font, axes| {
            asked.push((font.to_owned(), axes.to_vec()));
            name.map(Into::into)
        });
        assert_eq!(asked, [("Bahnschrift".to_owned(), vec![700.0, 100.0])]);
        let told = copied.doc.unlike.iter().any(|u| u.what == TextAxes);
        (copied.fonts(), told)
    };
    let fonts = |name: &str| ["ArialMT", name].map(String::from).into();
    let bold = "Bahnschrift-Bold";
    assert_eq!(placed(Some(bold)), (fonts(bold), false));
    assert_eq!(placed(None), (fonts("Bahnschrift"), true));
    // An object that texts in boxes run around: no matter where there are none.
    let around = format!(
        "{RED}|{SQUARE}|f|%_/ArtDictionary :|%_/XMLUID : (Ball) ; (AI10_ArtUID) ,|\
         %_6 /Real (AI11TextWrapOffset) ,|%_;|%_"
    );
    let text = |i: usize| format!("{around}|/AI11Text :|{i} /StoryIndex ,|;|0 () XW");
    assert_eq!(read(&setup, &text(7)).0.unlike, [unlike(TextWrap, "Ball")]);
    assert!(read(&setup, &text(0)).0.unlike.is_empty());
    // A painted frame is said, and what is after the text has the colour set in it.
    let framed = format!(
        "{RED}|/AI11Text :|0 /FrameIndex ,|7 /StoryIndex ,|/Art :|X=|4 As|0 0 0 0 0 0 1 Xa|\
         {SQUARE}|f|X+|; /ConfiningPath ,|;||{}|0 () XW|{SQUARE}|f",
        named("Frame")
    );
    let (doc, _) = read(&setup, &framed);
    assert_eq!(doc.unlike, [unlike(TextFrame, "Frame")]);
    let AiItem::Path(after) = &doc.artboards[0].layers[0].items[0] else {
        panic!("{doc:?}")
    };
    assert_eq!(after.paints[0].brush, Brush::Solid([0.0, 0.0, 1.0, 1.0]));
}

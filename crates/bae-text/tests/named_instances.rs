//! Variable fonts by the names of their instances, against After Effects
//! 26.2.1 (`sourceRectAtTime`, `baselineLocs`). Only where the system has the
//! fonts (macOS).

use bae_model::TextDocument;
use bae_text::{FontMatch, FontSystem, layout_text};

const LATIN: &str = "Hamburg 0123";
/// (Letters by themselves: AE does not join them here.)
const SYRIAC: &str = "\u{712} \u{713} \u{712}";

/// PostScript name, style, text, width of the line, and the rectangle of the
/// letters: left, top, width, height. 48 pixels.
type Row = (
    &'static str,
    &'static str,
    &'static str,
    Option<f64>,
    [f64; 4],
);
#[rustfmt::skip]
const ROWS: [Row; 16] = [
    ("Skia-Regular", "Regular", LATIN, Some(309.5391), [5.4609, -34.3594, 301.5469, 45.0234]),
    ("Skia-Black", "Black", LATIN, Some(350.0859), [2.5312, -34.3594, 347.5312, 45.1014]),
    ("Skia-Light", "Light", LATIN, Some(286.9453), [5.2031, -34.3594, 279.4453, 45.0234]),
    ("Skia-BlackCondensed", "Black Condensed", LATIN, Some(266.6016), [0.9921, -34.3594, 265.9845, 45.1014]),
    ("Skia-LightExtended", "Light Extended", LATIN, Some(368.2500), [5.5078, -34.3594, 359.8594, 45.0234]),
    ("Skia-Bold", "Bold", LATIN, Some(327.0703), [4.1953, -34.3594, 321.4219, 45.0546]),
    ("STIXTwoText", "Regular", LATIN, Some(301.4400), [1.7280, -33.8880, 297.2640, 45.1680]),
    ("STIXTwoTextRoman-Medium", "Medium", LATIN, Some(308.0160), [1.7280, -33.8880, 304.0320, 45.1680]),
    ("STIXTwoTextRoman-Bold", "Bold", LATIN, Some(322.3680), [1.6800, -33.8880, 318.9120, 45.1680]),
    ("STIXTwoTextItalic-SemiBoldItalic", "SemiBold Italic", LATIN, Some(309.3600), [-0.8160, -33.8400, 309.3600, 44.7840]),
    ("KefaIII-Light", "Light", LATIN, Some(273.7440), [2.6400, -33.4080, 268.7040, 44.2080]),
    ("KefaIII-ExtraBold", "ExtraBold", LATIN, Some(327.8880), [2.1600, -33.4080, 324.3360, 44.2080]),
    ("NotoSansSyriac-Thin", "Thin", SYRIAC, Some(161.4240), [2.8800, -23.0880, 154.7520, 40.8480]),
    ("NotoSansSyriac-Black", "Black", SYRIAC, Some(181.2000), [1.8240, -30.2880, 176.5920, 48.6240]),
    // Axes set by hand.
    ("Skia_2.500wght_1.100wdth", "2.500wght_1.100wdth", LATIN, None, [3.5625, -34.3594, 359.8594, 45.0703]),
    ("STIXTwoTextRoman_450.000wght_0ital", "450.000wght_0ital", LATIN, None, [1.7280, -33.8880, 300.7200, 45.1680]),
];

#[test]
fn instances_are_as_wide_and_as_large_as_in_after_effects() {
    let mut fonts = FontSystem::new();
    let mut off = Vec::new();
    for (name, style, text, width, rect) in ROWS {
        let own = name.split(['-', '_']).next().unwrap();
        let family = match own {
            "Skia" => "Skia",
            "KefaIII" => "Kefa III",
            "NotoSansSyriac" => "Noto Sans Syriac",
            _ => "STIX Two Text",
        };
        if fonts.faces(family).is_empty() {
            continue;
        }
        let FontMatch::Found(face) = fonts.resolve(name) else {
            panic!("{name} is not found");
        };
        assert_eq!(face.postscript_name, name);
        assert_eq!(face.instance.expect("a variable font").style, style);
        let layout = layout_text(&mut fonts, &TextDocument::new(text, name, 48.0));
        let r = layout.source_rect().unwrap();
        let mut said = vec![r.x0, r.y0, r.width(), r.height()];
        let mut ae = rect.to_vec();
        if let Some(width) = width {
            said.push(layout.lines[0].width);
            ae.push(width);
        }
        println!("{name}: {said:.3?} AE {ae:.3?}");
        if said.iter().zip(&ae).any(|(a, b)| (a - b).abs() > 0.15) {
            off.push(name);
        }
    }
    assert!(off.is_empty(), "{off:?}");
}

/// Whatever variable fonts there are: each instance is found by its name, at
/// its own place, and said to be where it is.
#[test]
fn every_instance_is_found_by_its_name() {
    let mut fonts = FontSystem::new();
    let mut seen = 0;
    for family in fonts.families() {
        for face in fonts.faces(&family) {
            let Some(instance) = &face.instance else {
                continue;
            };
            seen += 1;
            let name = &face.postscript_name;
            println!("{name}: {} {:?}", instance.style, instance.variation);
            assert!(name.is_ascii() && !name.contains(' '), "{name:?}");
            let FontMatch::Found(found) = fonts.resolve(name) else {
                panic!("{name} is not found");
            };
            assert_eq!(found.postscript_name, *name);
            // (The system may have the font twice.)
            let Some(there) = &found.instance else {
                continue;
            };
            let vector: Vec<f32> = there.variation.iter().map(|(_, v)| *v).collect();
            assert_eq!(fonts.design_vector(name), vector);
            assert!(fonts.cool_type(name).is_some(), "{name}");
        }
    }
    println!("{seen} instances");
}

/// Each instance is in the family's list once, under its own style, and all
/// draw differently.
#[test]
fn a_familys_faces_are_its_instances() {
    let mut fonts = FontSystem::new();
    let faces = fonts.faces("Skia");
    if faces.is_empty() {
        return;
    }
    let names: Vec<_> = faces.iter().map(|f| f.postscript_name.as_str()).collect();
    let ae = [
        "Skia-Black",
        "Skia-Extended",
        "Skia-Condensed",
        "Skia-Light",
        "Skia-Regular",
        "Skia-BlackExtended",
        "Skia-LightExtended",
        "Skia-BlackCondensed",
        "Skia-LightCondensed",
        "Skia-Bold",
    ];
    assert_eq!(names, ae);
    let mut widths: Vec<i64> = ae
        .iter()
        .map(|name| layout_text(&mut fonts, &TextDocument::new(LATIN, *name, 48.0)))
        .map(|l| (l.lines[0].width * 16.0) as i64)
        .collect();
    widths.sort_unstable();
    widths.dedup();
    assert_eq!(widths.len(), ae.len());
    assert_eq!(
        fonts.postscript_name("Skia").as_deref(),
        Some("Skia-Regular")
    );
    assert_eq!(fonts.axes("Skia-Black").len(), 2);
    assert!(fonts.font_file("Skia-Black").is_some());
    for missing in ["Skia-Heavy", "Skia_wght", "Skia_x1.0wght", "Skia_"] {
        assert_eq!(fonts.resolve(missing), FontMatch::Missing, "{missing}");
    }
}

/// A place on the axes, as a font of Illustrator's data has it, has the name After Effects gives it.
#[test]
fn places_on_the_axes_have_names() {
    let mut fonts = FontSystem::new();
    let named = [
        ("Skia-Regular", vec![2.5, 1.1], "Skia_2.500wght_1.100wdth"),
        (
            "STIXTwoText",
            vec![450.0],
            "STIXTwoTextRoman_450.000wght_0ital",
        ),
    ];
    for (font, values, name) in named {
        if fonts.resolve(font) == FontMatch::Missing {
            continue;
        }
        assert_eq!(fonts.name_on_axes(font, &values).as_deref(), Some(name));
        assert_eq!(fonts.name_on_axes(font, &values[1..]), None);
    }
    for name in ["Skia-Black", "Skia-Regular", "STIXTwoTextRoman-Medium"] {
        let FontMatch::Found(face) = fonts.resolve(name) else {
            continue;
        };
        let instance = face.instance.unwrap();
        let values: Vec<f32> = instance.variation.iter().map(|(_, v)| *v).collect();
        assert_eq!(
            fonts.name_on_axes(&instance.font, &values).as_deref(),
            Some(name)
        );
    }
    assert_eq!(fonts.name_on_axes("ArialMT", &[1.0]), None);
    assert_eq!(fonts.name_on_axes("No-Such-Font", &[1.0]), None);
}

//! Layout with the machine's system fonts (macOS / Windows always have Latin and
//! Chinese fonts; tests that need a font the machine lacks skip with a note).

use bae_model::TextDocument;
use bae_text::{CharKind, FontMatch, FontSystem, layout_text};

const LATIN: &[&str] = &[
    "ArialMT",
    "Helvetica",
    "SegoeUI",
    "DejaVuSans",
    "Roboto-Regular",
];
const CJK_FAMILIES: &[&str] = &[
    "PingFang SC",
    "Microsoft YaHei",
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "Hiragino Sans GB",
    "Heiti SC",
];

fn doc(text: &str, font: &str) -> TextDocument {
    TextDocument::new(text, font, 50.0)
}

/// A Latin font installed on this machine (PostScript name).
fn latin(fonts: &mut FontSystem) -> Option<String> {
    for name in LATIN {
        if matches!(fonts.resolve(name), FontMatch::Found(_)) {
            return Some((*name).to_owned());
        }
    }
    eprintln!("skipping: no known Latin font installed");
    None
}

fn has_cjk(fonts: &mut FontSystem) -> bool {
    let families = fonts.families();
    let found = CJK_FAMILIES.iter().any(|f| families.iter().any(|g| g == f));
    if !found {
        eprintln!("skipping: no Chinese system font installed");
    }
    found
}

#[test]
fn system_fonts_are_enumerated_and_matched_by_postscript_name() {
    let mut fonts = FontSystem::new();
    let families = fonts.families();
    if families.is_empty() {
        eprintln!("skipping: no system fonts");
        return;
    }
    // Every face of some family resolves back to itself by PostScript name.
    let family = families
        .iter()
        .find(|f| !fonts.faces(f).is_empty())
        .cloned()
        .expect("a family with readable faces");
    for face in fonts.faces(&family) {
        match fonts.resolve(&face.postscript_name) {
            FontMatch::Found(found) => assert_eq!(found.postscript_name, face.postscript_name),
            FontMatch::Missing => panic!("{} did not resolve", face.postscript_name),
        }
    }
    // A family name resolves to its default face.
    assert!(matches!(fonts.resolve(&family), FontMatch::Found(f) if f.family == family));
    assert_eq!(fonts.resolve("NoSuchFont-Regular"), FontMatch::Missing);
}

#[test]
fn point_text_alignment_and_lines() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let left = layout_text(&mut fonts, &doc("Hello\rWorld", &font));
    assert_eq!(left.lines.len(), 2);
    assert_eq!(left.lines[0].baseline, 0.0, "first baseline at the origin");
    assert!(
        (left.lines[1].baseline - 60.0).abs() < 1e-9,
        "auto leading 120 %"
    );
    assert_eq!(left.lines[0].x, 0.0);
    let first = &left.chars[0];
    assert_eq!(first.source, 0..1);
    assert!(first.origin.x.abs() < 1e-3, "{:?}", first.origin);
    // Glyphs sit on the baseline: ink above it (negative y) and not far below.
    let b = left.bounds(false).unwrap();
    assert!(b.y0 < -25.0 && b.y1 < 15.0 + 60.0, "{b:?}");
    // The break is a character of its own and the second line starts at char 6.
    assert_eq!(left.chars[5].kind, CharKind::LineBreak);
    let second_line_first = &left.chars[left.lines[1].chars.start];
    assert_eq!(second_line_first.source, 6..7);
    assert_eq!(second_line_first.word, 1);

    let mut d = doc("Hello", &font);
    d.paragraph.justification = "center".to_owned();
    let center = layout_text(&mut fonts, &d);
    let w = center.lines[0].width;
    assert!(w > 50.0);
    assert!((center.lines[0].x + w / 2.0).abs() < 1e-6);
    d.paragraph.justification = "right".to_owned();
    let right = layout_text(&mut fonts, &d);
    assert!((right.lines[0].x + w).abs() < 1e-6);
    let last = right.runs[0].glyphs.last().unwrap();
    assert!(f64::from(last.x) < 0.0 && f64::from(last.x) > -w);

    // Explicit leading and baseline shift.
    let mut d = doc("a\rb", &font);
    d.style.leading = Some(80.0);
    d.style.baseline_shift = 10.0;
    let l = layout_text(&mut fonts, &d);
    assert_eq!(l.lines[1].baseline, 80.0);
    assert!((f64::from(l.runs[0].glyphs[0].y) + 10.0).abs() < 1e-3);
}

#[test]
fn box_first_baseline_uses_the_largest_nominal_ascender_on_the_first_line() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let mut probe = doc("d", &font);
    let ascender = -layout_text(&mut fonts, &probe).bounds(false).unwrap().y0;
    probe.box_size = Some([600., 300.]);
    probe.box_position = Some([10., -80.]);
    probe.text = "xx\rx".into();
    probe.paragraph.justification = "right".into();
    probe.paragraph.first_line_indent = 12.;
    probe.style.horizontal_scale = 75.;
    probe.style.vertical_scale = 50.;
    probe.style.leading = Some(110.);
    probe.edit_styles(1..2, |style| {
        style.font_size *= 1.5;
        style.horizontal_scale = 50.;
    });
    let layout = layout_text(&mut fonts, &probe);
    let expected = -80. + ascender * 1.5;
    assert!((layout.lines[0].baseline - expected).abs() < 0.1);
    assert!((layout.lines[1].baseline - expected - 110.).abs() < 0.1);
}

#[test]
fn tracking_widens_lines_but_not_their_trailing_edge() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let plain = layout_text(&mut fonts, &doc("ABCD", &font));
    let mut d = doc("ABCD", &font);
    d.style.tracking = 100.0; // 0.1 em = 5 px after each character
    let tracked = layout_text(&mut fonts, &d);
    let delta = tracked.lines[0].width - plain.lines[0].width;
    assert!((delta - 15.0).abs() < 0.01, "3 gaps × 5 px, got {delta}");
    // AE scales the tracking with the characters' width (#876).
    d.style.horizontal_scale = 75.;
    let compressed = layout_text(&mut fonts, &d);
    d.style.tracking = 0.;
    let untracked = layout_text(&mut fonts, &d);
    let delta = compressed.lines[0].width - untracked.lines[0].width;
    assert!(
        (delta - 11.25).abs() < 0.01,
        "3 gaps × 3.75 px, got {delta}"
    );
}

/// Character panel Horizontal / Vertical Scale: 200 % horizontal doubles the
/// advances and the ink's width, not its height; 50 % vertical halves the
/// ink's height and leaves the advances and the baseline alone.
#[test]
fn horizontal_and_vertical_scale_stretch_the_glyphs() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let plain = layout_text(&mut fonts, &doc("HH", &font));
    let mut d = doc("HH", &font);
    d.style.horizontal_scale = 200.0;
    let wide = layout_text(&mut fonts, &d);
    let mut d = doc("HH", &font);
    d.style.vertical_scale = 50.0;
    let short = layout_text(&mut fonts, &d);
    let ink = |l: &bae_text::TextLayout| l.bounds(false).unwrap();
    let close = |a: f64, b: f64| (a - b).abs() < 0.5;
    assert!(close(wide.chars[0].advance, 2.0 * plain.chars[0].advance));
    assert!(
        close(ink(&wide).width(), 2.0 * ink(&plain).width()),
        "{:?} {:?}",
        ink(&wide),
        ink(&plain)
    );
    assert!(close(ink(&wide).height(), ink(&plain).height()));
    assert!(close(short.chars[0].advance, plain.chars[0].advance));
    assert!(close(ink(&short).height(), ink(&plain).height() / 2.0));
    assert!(
        close(ink(&short).y1, ink(&plain).y1),
        "sits on the baseline"
    );
    assert_eq!(short.lines[0].baseline, plain.lines[0].baseline);
}

#[test]
fn chinese_falls_back_to_a_system_cjk_font() {
    let mut fonts = FontSystem::new();
    if !has_cjk(&mut fonts) {
        return;
    }
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    // Latin font with Chinese text: no tofu (glyph 0) for any character.
    let l = layout_text(&mut fonts, &doc("BAE 你好，世界", &font));
    let glyphs: Vec<_> = l.runs.iter().flat_map(|r| r.glyphs.iter()).collect();
    assert_eq!(
        glyphs.len(),
        8,
        "8 visible characters (the space has none): {glyphs:?}"
    );
    assert!(glyphs.iter().all(|g| g.id != 0), "tofu in {glyphs:?}");
    assert!(l.runs.len() >= 2, "Latin and CJK runs use different fonts");
    // A missing font still renders through the default font and fallback.
    let missing = layout_text(&mut fonts, &doc("缺失字体 Missing", "NoSuchFont-Regular"));
    assert_eq!(missing.font, FontMatch::Missing);
    assert!(
        missing
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .all(|g| g.id != 0)
    );
}

#[test]
fn chinese_paragraph_text_wraps_with_kinsoku() {
    let mut fonts = FontSystem::new();
    if !has_cjk(&mut fonts) {
        return;
    }
    let text = "这是一个用于检查中文段落换行的测试，标点不能出现在行首。第二句也一样！";
    let mut d = doc(text, "PingFangSC-Regular");
    d.style.font_size = 40.0;
    d.box_size = Some([250.0, 1000.0]);
    d.box_position = Some([-125.0, -40.0]);
    let l = layout_text(&mut fonts, &d);
    assert!(l.lines.len() >= 5, "{} lines", l.lines.len());
    let chars: Vec<char> = text.chars().collect();
    for line in &l.lines {
        let first = &l.chars[line.chars.start];
        let c = chars[first.source.start];
        assert!(!"，。！、".contains(c), "line starts with {c:?}");
        // Lines start at the box's left edge and stay inside the box.
        assert!((line.x + 125.0).abs() < 1e-6);
        assert!(line.width <= 250.0 + 0.5, "{}", line.width);
    }
    // Moving the box moves the baseline of the same shaped CJK text with it.
    d.box_position = Some([-125.0, 0.0]);
    let moved = layout_text(&mut fonts, &d);
    assert!((moved.lines[0].baseline - l.lines[0].baseline - 40.).abs() < 1e-6);
    assert!(!l.overset);

    // A short box oversets: later lines are not composed.
    d.box_size = Some([250.0, 100.0]);
    let short = layout_text(&mut fonts, &d);
    assert!(short.overset);
    assert!(short.lines.len() < l.lines.len());
    assert!(short.chars.len() < l.chars.len());
}

/// AE 26.2.1 composes a line of box text while its baseline is in the box,
/// its descenders or not: Arial 50 px shows three lines from 155.8 px.
#[test]
#[cfg(target_os = "macos")]
fn a_box_shows_the_lines_whose_baselines_fit() {
    let mut fonts = FontSystem::new();
    let mut d = TextDocument::new("Hxg\rHxg\rHxg", "ArialMT", 50.0);
    let mut lines = |height: f64| {
        d.box_size = Some([400.0, height]);
        let l = layout_text(&mut fonts, &d);
        (l.lines.len(), l.overset)
    };
    assert_eq!(lines(156.0), (3, false));
    assert_eq!(lines(155.0), (2, true));
    assert_eq!(lines(96.0), (2, true));
    assert_eq!(lines(95.0), (1, true));
}

#[test]
fn centred_paragraph_lines_centre_in_the_box() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let mut d = doc("one two three four five six", &font);
    d.paragraph.justification = "center".to_owned();
    d.box_size = Some([300.0, 500.0]);
    d.box_position = Some([0.0, 0.0]);
    let l = layout_text(&mut fonts, &d);
    assert!(l.lines.len() >= 2);
    for line in &l.lines {
        let centre = line.x + line.width / 2.0;
        assert!((centre - 150.0).abs() < 1e-6, "{line:?}");
    }
}

#[test]
fn all_caps_keeps_character_indices() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let mut d = doc("abc", &font);
    d.style.all_caps = true;
    let caps = layout_text(&mut fonts, &d);
    let upper = layout_text(&mut fonts, &doc("ABC", &font));
    let ids = |l: &bae_text::TextLayout| -> Vec<u32> {
        l.runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.id))
            .collect()
    };
    assert_eq!(ids(&caps), ids(&upper));
    assert_eq!(caps.chars[2].source, 2..3);
}

/// `sourceRectAtTime` counts a stroke's whole width around every character
/// that has one, over or under the fill and whatever its join (AE 26.2.1:
/// a 20 px stroke grows the rectangle by 20 on each side).
#[test]
fn source_rect_grows_by_the_whole_stroke_width() {
    let mut fonts = bae_text::FontSystem::new();
    let mut doc = bae_model::TextDocument::new("Stroke", "ArialMT", 90.0);
    let plain = layout_text(&mut fonts, &doc);
    let Some(ink) = plain.source_rect() else {
        return; // no font here
    };
    assert_eq!(plain.bounds(false), Some(ink));
    doc.edit_styles(0..usize::MAX, |s| {
        s.stroke_color = Some([1.0, 0.0, 0.0, 1.0]);
        s.stroke_width = 20.0;
    });
    let stroked = layout_text(&mut fonts, &doc).source_rect().unwrap();
    let want = ink.inflate(20.0, 20.0);
    assert!((stroked.x0 - want.x0).abs() < 1e-3 && (stroked.x1 - want.x1).abs() < 1e-3);
    assert!((stroked.y0 - want.y0).abs() < 1e-3 && (stroked.y1 - want.y1).abs() < 1e-3);
    // Only the first two characters: the right side stays.
    doc.edit_styles(2..usize::MAX, |s| s.stroke_color = None);
    let first = layout_text(&mut fonts, &doc).source_rect().unwrap();
    assert!((first.x0 - want.x0).abs() < 1e-3 && (first.x1 - ink.x1).abs() < 1e-3);
}

/// `sourceRectAtTime` measures text with the provider's fonts and shapes from
/// their geometry.
#[cfg(feature = "render")]
#[test]
fn provider_measures_text_and_shapes_for_expressions() {
    use bae_anim::{EvaluatedPrim, SourceBounds};
    use bae_model::{PrimPath, PrimType, Value};
    let provider = bae_text::render::TextProvider::new();
    let doc = bae_model::TextDocument::new("Hello", "ArialMT", 50.0);
    let text = bae_anim::SourceText {
        doc: &doc,
        animators: &[],
        anchor: Default::default(),
        path: None,
    };
    let [left, top, w, h] = provider.text(&text).expect("text bounds");
    assert!(w > 50.0 && h > 20.0, "{w} × {h}");
    let prim = |path: &str, ty: PrimType, attrs: Vec<(&str, Value)>| EvaluatedPrim {
        path: PrimPath::new(path).unwrap(),
        prim_type: Some(ty),
        attrs: std::sync::Arc::new(attrs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()),
        children: Vec::new().into(),
    };
    // Text animators count (AE): every character 30 right and 40 up.
    let mut moved = prim(
        "/a",
        PrimType::TEXT_ANIMATOR,
        vec![("animator:position", Value::Vec3([30.0, -40.0, 0.0]))],
    );
    moved.children = vec![prim("/a/s", PrimType::TEXT_SELECTOR, vec![])].into();
    let animated = provider.text(&bae_anim::SourceText {
        animators: &[moved],
        ..text
    });
    let animated = animated.expect("animated text bounds");
    for (got, want) in animated.iter().zip([left + 30.0, top - 40.0, w, h]) {
        assert!((got - want).abs() < 1e-3, "{animated:?}");
    }
    let rect = prim(
        "/r",
        PrimType::RECT,
        vec![("size", Value::Vec2([100.0, 50.0]))],
    );
    let fill = prim("/f", PrimType::FILL, vec![]);
    let r = provider.shapes(&[rect, fill], false).expect("shape bounds");
    assert_eq!(r, [-50.0, -25.0, 100.0, 50.0]);
}

#[test]
fn mixed_styles_share_a_line_and_paragraphs_have_independent_margins() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let mut doc = TextDocument::new("Abc\nDe", font, 20.);
    doc.edit_styles(1..2, |s| {
        s.font_size = 40.;
        s.fill_color = [1., 0., 0., 1.];
        s.baseline_shift = 6.;
    });
    doc.edit_paragraphs(4..6, |p| {
        p.left_indent = 12.;
        p.first_line_indent = 8.;
    });
    let l = layout_text(&mut fonts, &doc);
    assert_eq!(
        l.chars.iter().map(|c| c.source.start).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    assert_eq!(l.chars[1].origin.y, -6.);
    assert_eq!(
        l.runs
            .iter()
            .find(|r| r.glyphs.iter().any(|g| g.char_index == 1))
            .unwrap()
            .font_size,
        40.
    );
    assert_eq!(l.lines[1].x, 20.);
    let c = &l.chars[4];
    assert_eq!(
        l.cursor_at(c.origin.x + 0.1 * c.advance, l.lines[1].baseline),
        Some(4)
    );
}

#[test]
fn vertical_columns_keep_punctuation_and_combined_digits_together() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let mut d = doc("中日、文12A", &font);
    d.line_orientation = bae_model::LineOrientation::Vertical;
    d.box_size = Some([300., 101.]);
    d.edit_styles(4..6, |s| {
        s.baseline_direction = bae_model::BaselineDirection::TateChuYoko;
        s.fill_color = [1., 0., 0., 1.];
    });
    let l = layout_text(&mut fonts, &d);
    assert!(l.lines.len() >= 3);
    assert!(l.lines.windows(2).all(|p| p[0].baseline > p[1].baseline));
    assert_eq!(
        l.chars[1].line, l.chars[2].line,
        "closing punctuation stays with previous glyph"
    );
    let digits = &l.chars[4..6];
    assert!(
        digits
            .iter()
            .all(|c| c.combined_em.is_some() && c.paint.fill == Some([1., 0., 0., 1.]))
    );
    assert!(digits[1].origin.x > digits[0].origin.x);
    assert_eq!(digits[1].origin.y, digits[0].origin.y);
    let basis = |index| {
        l.runs
            .iter()
            .find(|r| r.glyphs.iter().any(|g| g.char_index == index))
            .unwrap()
            .basis
    };
    assert_eq!(basis(0), kurbo::Affine::IDENTITY, "upright CJK");
    assert_eq!(
        basis(6).as_coeffs(),
        [0., 1., -1., 0., 0., 0.],
        "clockwise Latin"
    );
    assert!(l.bounds(false).unwrap().height() > 0.);
}

#[test]
fn vertical_point_tracking_leading_shift_and_roman_alignment() {
    let mut fonts = FontSystem::new();
    let Some(font) = latin(&mut fonts) else {
        return;
    };
    let mut d = doc("AB\nC", &font);
    d.line_orientation = bae_model::LineOrientation::Vertical;
    d.style.tracking = 100.;
    d.style.leading = Some(70.);
    d.style.baseline_shift = 5.;
    d.style.baseline_direction = bae_model::BaselineDirection::UprightRoman;
    let l = layout_text(&mut fonts, &d);
    assert_eq!(l.lines.len(), 2);
    assert_eq!(l.chars[0].origin, kurbo::Point::new(5., 0.));
    assert_eq!(l.chars[1].origin.y, 55.);
    assert_eq!(l.chars[3].origin.x, -65.);
    assert!(l.runs.iter().all(|r| r.basis == kurbo::Affine::IDENTITY));
}

/// Packaging finds the file of an installed font (workstream 21), and an
/// opened package's fonts reach font systems made later; the same file twice
/// is registered once.
#[test]
fn installed_fonts_have_files_and_project_fonts_are_added() {
    let mut fonts = FontSystem::new();
    let Some(name) = latin(&mut fonts) else {
        return;
    };
    let (path, _index) = fonts.font_file(&name).expect("the installed font's file");
    assert!(path.is_file(), "{}", path.display());
    assert_eq!(fonts.font_file("NoSuchFont-Regular"), None);
    let data = std::fs::read(&path).unwrap();
    bae_text::add_project_fonts([data.clone()]);
    bae_text::add_project_fonts([data]);
    let mut later = FontSystem::new();
    assert!(matches!(later.resolve(&name), FontMatch::Found(_)));
    assert!(!later.families().is_empty());
}

/// AE 26.2.1 draws fonts with PostScript outlines (`CFF `) 66/65536 em per
/// unit, not 1/1000: `sourceRectAtTime` of "H" and "中" at 1000 px. Their
/// advances are not scaled, TrueType fonts are drawn at their size.
#[test]
fn postscript_outlines_are_as_large_as_in_ae() {
    let mut fonts = FontSystem::new();
    let near = |r: kurbo::Rect, [left, top, w, h]: [f64; 4], what: &str| {
        let got = [r.x0, r.y0, r.width(), r.height()];
        let close = got
            .iter()
            .zip([left, top, w, h])
            .all(|(g, w)| (g - w).abs() < 0.15);
        assert!(close, "{what}: {got:?}, AE has {:?}", [left, top, w, h]);
    };
    for (font, text, want) in [
        (
            "HiraginoSansGB-W3",
            "H",
            [77.545, -771.423, 628.418, 765.381],
        ),
        (
            "HiraginoSansGB-W3",
            "中",
            [105.743, -839.905, 795.593, 912.415],
        ),
        ("STHeitiSC-Medium", "中", [127.0, -809.0, 745.0, 908.0]),
        ("ArialMT", "H", [80.078, -715.82, 561.523, 715.82]),
    ] {
        let layout = layout_text(&mut fonts, &TextDocument::new(text, font, 1000.0));
        if !matches!(layout.font, bae_text::FontMatch::Found(_)) {
            continue; // not on this machine
        }
        near(
            layout.source_rect().unwrap(),
            want,
            &format!("{font} {text}"),
        );
        // The next character starts where the font says.
        let two = layout_text(&mut fonts, &TextDocument::new(text.repeat(2), font, 1000.0));
        let step = two.source_rect().unwrap().width() - layout.source_rect().unwrap().width();
        let advance = layout.lines[0].width;
        assert!(
            (step - advance).abs() < 0.2,
            "{font} {text}: {step} and {advance}"
        );
    }
}

/// Vertical text stands where AE 26.2.1 puts it: `sourceRectAtTime` at 1000
/// pixels, point text at the origin and paragraph text in a box 3000 × 3500
/// around it. Sideways letters have the middle of their capitals on the
/// column's centre, the first column's ascenders touch the box, combined
/// digits keep their width, and Horizontal and Vertical Scale are the
/// screen's.
#[test]
fn vertical_text_stands_where_ae_puts_it() {
    use bae_model::BaselineDirection::{Default as Sideways, TateChuYoko, UprightRoman};
    const ARIAL: &str = "ArialMT";
    const TIMES: &str = "TimesNewRomanPSMT";
    const HEITI: &str = "STHeitiSC-Medium";
    const HIRAGINO: &str = "HiraginoSansGB-W3";
    /// Horizontal and Vertical Scale, Tracking.
    const PLAIN: [f64; 3] = [100.0, 100.0, 0.0];
    let mut fonts = FontSystem::new();
    let mut failed = Vec::new();
    for (font, text, direction, [h, v, tracking], boxed, want) in [
        (
            ARIAL,
            "H",
            Sideways,
            PLAIN,
            false,
            [-357.99, 80.08, 715.82, 561.52],
        ),
        (
            ARIAL,
            "HH",
            Sideways,
            PLAIN,
            false,
            [-357.99, 80.08, 715.82, 1283.69],
        ),
        (
            ARIAL,
            "g",
            Sideways,
            PLAIN,
            false,
            [-568.44, 32.23, 740.72, 457.03],
        ),
        (
            TIMES,
            "H",
            Sideways,
            PLAIN,
            false,
            [-331.50, 17.09, 662.11, 684.57],
        ),
        (
            HIRAGINO,
            "H",
            Sideways,
            PLAIN,
            false,
            [-376.95, 77.55, 765.38, 628.42],
        ),
        (
            HEITI,
            "H",
            Sideways,
            PLAIN,
            false,
            [-336.00, 79.00, 732.00, 524.00],
        ),
        (
            HEITI,
            "中",
            Sideways,
            PLAIN,
            false,
            [-373.00, 50.99, 745.00, 908.00],
        ),
        (
            HIRAGINO,
            "中",
            Sideways,
            PLAIN,
            false,
            [-394.26, 40.09, 795.59, 912.42],
        ),
        (
            HEITI,
            "中H",
            Sideways,
            PLAIN,
            false,
            [-373.00, 50.99, 769.00, 1552.02],
        ),
        (
            HEITI,
            "中12中",
            Sideways,
            PLAIN,
            false,
            [-373.00, 50.99, 787.00, 3016.00],
        ),
        // Paragraph text.
        (
            ARIAL,
            "H",
            Sideways,
            PLAIN,
            true,
            [784.01, -1669.92, 715.82, 561.52],
        ),
        (
            TIMES,
            "H",
            Sideways,
            PLAIN,
            true,
            [805.01, -1732.91, 662.11, 684.57],
        ),
        (
            HIRAGINO,
            "H",
            Sideways,
            PLAIN,
            true,
            [740.05, -1672.45, 765.38, 628.42],
        ),
        (
            HIRAGINO,
            "中",
            Sideways,
            PLAIN,
            true,
            [722.75, -1709.91, 795.59, 912.42],
        ),
        (
            HEITI,
            "中",
            Sideways,
            PLAIN,
            true,
            [713.00, -1699.01, 745.00, 908.00],
        ),
        (
            HEITI,
            "中H",
            Sideways,
            PLAIN,
            true,
            [713.00, -1699.01, 769.00, 1552.02],
        ),
        (
            ARIAL,
            "H\rH",
            Sideways,
            PLAIN,
            true,
            [-415.99, -1669.92, 1915.82, 561.52],
        ),
        (
            HEITI,
            "中\r中",
            Sideways,
            PLAIN,
            true,
            [-487.00, -1699.01, 1945.00, 908.00],
        ),
        // Horizontal Scale, Vertical Scale, Tracking.
        (
            ARIAL,
            "HH",
            Sideways,
            [50.0, 100.0, 0.0],
            false,
            [-179.00, 80.08, 357.91, 1283.69],
        ),
        (
            ARIAL,
            "HH",
            Sideways,
            [100.0, 50.0, 0.0],
            false,
            [-357.99, 40.04, 715.82, 641.85],
        ),
        (
            ARIAL,
            "HH",
            Sideways,
            [100.0, 50.0, 200.0],
            false,
            [-357.99, 40.04, 715.82, 841.85],
        ),
        (
            ARIAL,
            "HH",
            Sideways,
            [50.0, 100.0, 200.0],
            false,
            [-179.00, 80.08, 357.91, 1383.69],
        ),
        (
            HEITI,
            "中中",
            Sideways,
            [50.0, 100.0, 0.0],
            false,
            [-186.50, 50.99, 372.50, 1908.00],
        ),
        (
            HEITI,
            "中中",
            Sideways,
            [100.0, 50.0, 0.0],
            false,
            [-373.00, 25.49, 745.00, 954.00],
        ),
        (
            HEITI,
            "中中",
            Sideways,
            [100.0, 50.0, 200.0],
            false,
            [-373.00, 25.49, 745.00, 1154.00],
        ),
        (
            ARIAL,
            "H",
            Sideways,
            [50.0, 100.0, 0.0],
            true,
            [963.01, -1669.92, 357.91, 561.52],
        ),
        (
            HEITI,
            "中",
            Sideways,
            [50.0, 100.0, 0.0],
            true,
            [899.50, -1699.01, 372.50, 908.00],
        ),
        (
            HEITI,
            "中",
            Sideways,
            [100.0, 50.0, 0.0],
            true,
            [713.00, -1724.51, 745.00, 454.00],
        ),
        // Standard Vertical Roman Alignment off, and Tate-Chu-Yoko.
        (
            ARIAL,
            "HH",
            UprightRoman,
            PLAIN,
            false,
            [-281.01, 142.32, 561.52, 1715.82],
        ),
        // A space takes its own width.
        (
            ARIAL,
            "H H",
            UprightRoman,
            PLAIN,
            false,
            [-281.01, 142.32, 561.52, 1993.65],
        ),
        (
            ARIAL,
            "HH",
            UprightRoman,
            [50.0, 100.0, 0.0],
            false,
            [-140.50, 142.32, 280.76, 1715.82],
        ),
        (
            ARIAL,
            "HH",
            UprightRoman,
            [100.0, 50.0, 0.0],
            false,
            [-281.01, 71.16, 561.52, 857.91],
        ),
        (
            ARIAL,
            "HH",
            UprightRoman,
            PLAIN,
            true,
            [861.00, -1607.68, 561.52, 1715.82],
        ),
        (
            HEITI,
            "中H",
            UprightRoman,
            PLAIN,
            false,
            [-373.00, 50.99, 745.00, 1749.00],
        ),
        (
            ARIAL,
            "12",
            TateChuYoko,
            PLAIN,
            false,
            [-447.27, 139.40, 950.68, 718.75],
        ),
        (
            ARIAL,
            "1234",
            TateChuYoko,
            PLAIN,
            false,
            [-1003.42, 139.40, 2067.38, 731.45],
        ),
        (
            ARIAL,
            "12",
            TateChuYoko,
            [50.0, 100.0, 0.0],
            false,
            [-223.63, 139.40, 475.34, 718.75],
        ),
        (
            ARIAL,
            "12",
            TateChuYoko,
            [100.0, 50.0, 0.0],
            false,
            [-447.27, 69.70, 950.68, 359.38],
        ),
        (
            ARIAL,
            "12",
            TateChuYoko,
            PLAIN,
            true,
            [694.74, -1610.60, 950.68, 718.75],
        ),
        // Vertical forms.
        (
            HEITI,
            "。、",
            Sideways,
            PLAIN,
            false,
            [106.00, 40.99, 281.00, 1246.00],
        ),
        (
            HEITI,
            "（中）",
            Sideways,
            PLAIN,
            false,
            [-443.00, 641.99, 885.00, 1702.00],
        ),
        (
            HIRAGINO,
            "。",
            Sideways,
            PLAIN,
            false,
            [149.57, 69.29, 302.12, 302.12],
        ),
    ] {
        let mut d = TextDocument::new(text, font, 1000.0);
        d.line_orientation = bae_model::LineOrientation::Vertical;
        d.style.baseline_direction = direction;
        (d.style.horizontal_scale, d.style.vertical_scale) = (h, v);
        d.style.tracking = tracking;
        if boxed {
            d.box_size = Some([3000.0, 3500.0]);
            d.box_position = Some([-1500.0, -1750.0]);
        }
        let layout = layout_text(&mut fonts, &d);
        if !matches!(layout.font, bae_text::FontMatch::Found(_)) {
            continue; // not on this machine
        }
        let r = layout.source_rect().unwrap();
        let got = [r.x0, r.y0, r.width(), r.height()];
        if got
            .iter()
            .zip(want)
            .any(|(g, w): (&f64, f64)| (g - w).abs() > 1.0)
        {
            let got = got.map(|v| (v * 100.0).round() / 100.0);
            let how = format!("{direction:?} {h} {v} {tracking} box {boxed}");
            failed.push(format!("{font} {text:?} {how}: {got:?}, AE {want:?}"));
        }
    }
    assert!(failed.is_empty(), "\n{}", failed.join("\n"));
}

/// A column of vertical text shows once the box is wide enough for it, the
/// first one too (AE 26.2.1, the narrowest boxes at 1000 pixels).
#[test]
fn vertical_columns_show_when_they_fit() {
    let mut fonts = FontSystem::new();
    for (font, text, columns, narrowest) in [
        ("ArialMT", "H", 1, 681.0),
        ("TimesNewRomanPSMT", "H", 1, 677.0),
        ("HiraginoSansGB-W3", "中", 1, 728.0),
        ("STHeitiSC-Medium", "中", 1, 779.0),
        ("ArialMT", "H\rH", 2, 1881.0),
        ("STHeitiSC-Medium", "中\r中", 2, 1979.0),
    ] {
        for (width, shown) in [(narrowest - 2.0, columns - 1), (narrowest + 1.0, columns)] {
            let mut d = TextDocument::new(text, font, 1000.0);
            d.line_orientation = bae_model::LineOrientation::Vertical;
            d.box_size = Some([width, 3500.0]);
            d.box_position = Some([-width / 2.0, -1750.0]);
            let layout = layout_text(&mut fonts, &d);
            if !matches!(layout.font, bae_text::FontMatch::Found(_)) {
                continue; // not on this machine
            }
            assert_eq!(layout.lines.len(), shown, "{font} {text:?} in {width}");
            assert_eq!(
                layout.overset,
                shown < columns,
                "{font} {text:?} in {width}"
            );
        }
    }
}

/// The font's own kerning of a pair is what its pair moves; hand kerning by as
/// much, with that off, lays the text out the same.
#[test]
fn pair_kerning_is_what_the_font_has() {
    let mut fonts = bae_text::FontSystem::new();
    let mut doc = bae_model::TextDocument::new("AVHH", "ArialMT", 100.0);
    let kern = bae_text::pair_kerning(&mut fonts, &doc, 0);
    if fonts.postscript_name("ArialMT").is_some() {
        assert_eq!(kern, -74.0);
    }
    assert_eq!(bae_text::pair_kerning(&mut fonts, &doc, 2), 0.0);
    assert_eq!(
        bae_text::pair_kerning(&mut fonts, &doc, 3),
        0.0,
        "nothing after it"
    );
    let own = bae_text::layout_text(&mut fonts, &doc);
    doc.edit_styles(0..1, |s| {
        (s.auto_kern, s.kerning) = (bae_model::AutoKern::None, kern);
    });
    let by_hand = bae_text::layout_text(&mut fonts, &doc);
    let off = (own.chars[1].origin.x - by_hand.chars[1].origin.x).abs();
    assert!(off < 0.06, "{off}");
}

//! Selector weights, group composition and AE frame measurements.
use bae_anim::{EvaluatedPrim, TextAnchor};
use bae_model::{PrimPath, PrimType, TextDocument, Value};
use bae_text::{FontSystem, TextLayout, animator::apply_animators, layout_text};
use kurbo::{Affine, Vec2};

fn prim(ty: PrimType, attrs: &[(&str, Value)]) -> EvaluatedPrim {
    EvaluatedPrim {
        path: PrimPath::new("/test").unwrap(),
        prim_type: Some(ty),
        attrs: std::sync::Arc::new(
            attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        ),
        children: Vec::new().into(),
    }
}

fn selector(based_on: &str, start: f64, end: f64, offset: f64) -> EvaluatedPrim {
    prim(
        PrimType::TEXT_SELECTOR,
        &[
            ("based_on", Value::Enum(based_on.into())),
            ("units", Value::Enum("index".into())),
            ("start", start.into()),
            ("end", end.into()),
            ("offset", offset.into()),
        ],
    )
}

#[test]
fn square_units_offset_reversal_and_add() {
    let mut fonts = FontSystem::new();
    let mut layout = layout_text(&mut fonts, &TextDocument::new("AB C\rD", "ArialMT", 40.0));
    let mut group = prim(
        PrimType::TEXT_ANIMATOR,
        &[
            ("animator:position", Value::Vec3([0.0, 20.0, 0.0])),
            ("animator:opacity", 20.0.into()),
        ],
    );
    for (unit, expected) in [
        ("characters", [0., 1., 0., 0., 0.]),
        ("characters_excluding_spaces", [0., 1., 0., 0., 0.]),
        ("words", [0., 0., 0., 1., 0.]),
        ("lines", [0., 0., 0., 0., 1.]),
    ] {
        group.children = vec![selector(unit, 1.0, 0.0, 1.0)].into();
        apply_animators(
            &mut layout,
            std::slice::from_ref(&group),
            TextAnchor::default(),
        );
        let delta: Vec<_> = layout
            .styles
            .iter()
            .zip(&layout.chars)
            .filter(|(_, c)| c.kind != bae_text::CharKind::LineBreak)
            .map(|(s, c)| (s.transform * c.origin).y - c.origin.y)
            .collect();
        assert_eq!(delta, expected.map(|v| v * 20.), "{unit}");
    }
    group.children = vec![selector("characters_excluding_spaces", 2.25, 3.0, 0.0); 2].into();
    apply_animators(&mut layout, &[group], TextAnchor::default());
    let i = layout
        .chars
        .iter()
        .position(|c| c.source.start == 3)
        .unwrap();
    assert_eq!(layout.styles[i].transform.translation(), Vec2::new(0., 20.));
    assert!((layout.styles[i].opacity - 0.2).abs() < 1e-5);
}

#[test]
fn rotation_scale_color_and_balanced_tracking() {
    let mut fonts = FontSystem::new();
    let mut layout = layout_text(&mut fonts, &TextDocument::new("HH", "ArialMT", 40.0));
    let mut group = prim(
        PrimType::TEXT_ANIMATOR,
        &[
            ("animator:scale", Value::Vec3([300., 100., 100.])),
            ("animator:rotation", 180.0.into()),
            ("animator:tracking", 12.0.into()),
            ("animator:fill_color", Value::Color([1., 0., 0., 1.])),
        ],
    );
    group.children = vec![selector("characters", 0., 0.5, 0.)].into();
    let hash = layout.content_hash();
    apply_animators(&mut layout, &[group], TextAnchor::default());
    let pivot = layout.chars[0].origin + Vec2::new(layout.chars[0].advance * 0.5, 0.);
    let transformed = layout.styles[0].transform * (pivot + Vec2::new(1.0, 0.0));
    assert!((transformed - (pivot + Vec2::new(0., 2.))).hypot() < 1e-7);
    assert_eq!(layout.styles[0].paint.fill, Some([1., 0.5, 0.5, 1.]));
    assert_eq!(layout.styles[1].transform.translation(), Vec2::new(3., 0.));
    assert_ne!(layout.content_hash(), hash);
    apply_animators(&mut layout, &[], TextAnchor::default());
    assert_eq!(layout.content_hash(), hash);
}

// For each isolated H, measure the top ink row and peak alpha. Comparing the
// change from the plain frame removes platform differences in font hinting.
fn glyph_metrics(rgba: &[u8], width: usize) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let mut ink = None;
    for x in 0..width {
        let mut column = rgba
            .chunks_exact(width * 4)
            .enumerate()
            .filter_map(|(y, row)| {
                let a = row[4 * x + 3];
                (a > 1).then_some((y as i32, i32::from(a)))
            })
            .peekable();
        if column.peek().is_some() {
            let (top, peak) = ink.get_or_insert((i32::MAX, 0));
            for (y, a) in column {
                *top = (*top).min(y);
                *peak = (*peak).max(a);
            }
        } else if let Some(metrics) = ink.take() {
            out.push(metrics);
        }
    }
    out.extend(ink);
    out
}

fn golden_metrics(bytes: &[u8]) -> Vec<(i32, i32)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut frame = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut frame).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    glyph_metrics(&frame, info.width as usize)
}

fn render_metrics(layout: &TextLayout, width: u16, height: u16) -> Vec<(i32, i32)> {
    let mut ctx = vello_cpu::RenderContext::new(width, height);
    bae_text::render::draw_cpu(&mut ctx, layout, Affine::translate((16., 50.)));
    let mut pixels = vello_cpu::Pixmap::new(width, height);
    ctx.render(&mut pixels, &mut vello_cpu::Resources::new());
    glyph_metrics(pixels.data_as_u8_slice(), usize::from(width))
}

#[test]
fn square_position_and_opacity_match_ae_frames() {
    let spec: serde_json::Value = serde_json::from_str(include_str!("ae/cases.json")).unwrap();
    let (w, h) = (
        spec["width"].as_u64().unwrap() as u16,
        spec["height"].as_u64().unwrap() as u16,
    );
    let doc = TextDocument::new(
        spec["text"].as_str().unwrap(),
        spec["font"].as_str().unwrap(),
        spec["size"].as_f64().unwrap(),
    );
    let mut layout = layout_text(&mut FontSystem::new(), &doc);
    let base = render_metrics(&layout, w, h);
    let case = &spec["cases"][1];
    let number = |key: &str| case[key].as_f64().unwrap();
    let pos = &case["position"];
    let mut group = prim(
        PrimType::TEXT_ANIMATOR,
        &[
            (
                "animator:position",
                Value::Vec3([pos[0].as_f64().unwrap(), pos[1].as_f64().unwrap(), 0.]),
            ),
            ("animator:opacity", number("opacity").into()),
        ],
    );
    group.children = vec![prim(
        PrimType::TEXT_SELECTOR,
        &[
            ("start", number("start").into()),
            ("end", number("end").into()),
            ("offset", number("offset").into()),
        ],
    )]
    .into();
    apply_animators(&mut layout, &[group], TextAnchor::default());
    let animated = render_metrics(&layout, w, h);
    let ae_base = golden_metrics(include_bytes!("ae/golden/plain.png"));
    let ae = golden_metrics(include_bytes!("ae/golden/square_half.png"));
    for metrics in [&base, &animated, &ae_base, &ae] {
        assert_eq!(metrics.len(), 4);
    }
    for i in 0..4 {
        assert_eq!(animated[i].0 - base[i].0, ae[i].0 - ae_base[i].0);
        assert!((animated[i].1 - ae[i].1).abs() <= 1);
    }
}

/// Expression Selector values (from the evaluator) per unit are the selection:
/// what the Range Selector above selects counts only through `selectorValue`
/// (AE 26.2.1, AE-TXT-076). A Mode of earlier projects is not read.
#[test]
fn an_expression_selector_replaces_the_selection_above() {
    let mut fonts = FontSystem::new();
    let mut layout = layout_text(&mut fonts, &TextDocument::new("ABC", "ArialMT", 40.0));
    let mut group = prim(
        PrimType::TEXT_ANIMATOR,
        &[("animator:position", Value::Vec3([0.0, 20.0, 0.0]))],
    );
    let expression = prim(
        PrimType::TEXT_SELECTOR,
        &[
            ("selector_type", Value::Enum("expression".into())),
            ("mode", Value::Enum("intersect".into())),
            (
                "values",
                Value::FloatList(vec![0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 0.25, 0.25, 0.25]),
            ),
        ],
    );
    // The range selects the first two characters.
    group.children = vec![selector("characters", 0.0, 2.0, 0.0), expression].into();
    apply_animators(
        &mut layout,
        std::slice::from_ref(&group),
        TextAnchor::default(),
    );
    let delta: Vec<f64> = layout
        .styles
        .iter()
        .zip(&layout.chars)
        .map(|(s, c)| (s.transform * c.origin).y - c.origin.y)
        .collect();
    assert_eq!(delta, [10.0, 20.0, 5.0]);
}

/// Anchor Point, Skew, Fill Hue / Opacity, Stroke Width and Line Spacing
/// (AE-TXT-055, 058, 062, 063, 065) on fully selected characters.
#[test]
fn transform_colour_stroke_and_line_spacing_properties() {
    let mut fonts = FontSystem::new();
    let mut doc = TextDocument::new("A\rB", "ArialMT", 40.0);
    doc.style.fill_color = [1.0, 0.0, 0.0, 1.0];
    doc.style.stroke_color = Some([0.0, 0.0, 1.0, 1.0]);
    doc.style.stroke_width = 2.0;
    let mut layout = layout_text(&mut fonts, &doc);
    let base = layout.chars.iter().map(|c| c.paint).collect::<Vec<_>>();
    let all = || selector("characters", 0.0, 100.0, 0.0);
    let run = |layout: &mut TextLayout, attrs: &[(&str, Value)]| {
        let mut group = prim(PrimType::TEXT_ANIMATOR, attrs);
        group.children = vec![all()].into();
        apply_animators(layout, std::slice::from_ref(&group), TextAnchor::default());
    };
    // Anchor point: the character moves the other way.
    run(
        &mut layout,
        &[("animator:anchor_point", Value::Vec3([5.0, 0.0, 0.0]))],
    );
    let o = layout.chars[0].origin;
    assert!(((layout.styles[0].transform * o).x - (o.x - 5.0)).abs() < 1e-9);
    // Skew 45° leans tops (y < 0 above the baseline) to the right.
    run(&mut layout, &[("animator:skew", 45.0.into())]);
    let top = o + Vec2::new(0.0, -10.0);
    let moved = layout.styles[0].transform * top - layout.styles[0].transform * o;
    assert!((moved.x - 10.0).abs() < 1e-6, "{moved:?}");
    // Fill Hue 120°: red turns green; Fill Opacity 50% halves the fill alpha.
    run(
        &mut layout,
        &[
            ("animator:fill_hue", 120.0.into()),
            ("animator:fill_opacity", 50.0.into()),
        ],
    );
    let fill = layout.styles[0].paint.fill.unwrap();
    assert!(
        fill[1] > 0.99 && fill[0] < 0.01 && (fill[3] - 0.5).abs() < 1e-6,
        "{fill:?}"
    );
    // Stroke Width adds to the document's.
    run(&mut layout, &[("animator:stroke_width", 3.0.into())]);
    let width = layout.styles[0].paint.stroke.unwrap().width;
    assert_eq!(width, base[0].stroke.unwrap().width + 3.0);
    // Line Spacing moves the second line only.
    run(
        &mut layout,
        &[("animator:line_spacing", Value::Vec2([0.0, 30.0]))],
    );
    let dy: Vec<f64> = layout
        .styles
        .iter()
        .zip(&layout.chars)
        .filter(|(_, c)| c.kind == bae_text::CharKind::Glyph)
        .map(|(s, c)| (s.transform * c.origin).y - c.origin.y)
        .collect();
    assert_eq!(dy, [0.0, 30.0]);
}

/// Text whose fill or stroke is off has one all the same for animators, fully
/// transparent (AE 26.2.1): Fill Opacity brings it out in the document's
/// color, Stroke Opacity with Stroke Width the stroke in the color it had;
/// their colors or width alone show nothing.
#[test]
fn animators_bring_out_a_fill_or_stroke_that_is_off() {
    let mut fonts = FontSystem::new();
    let mut doc = TextDocument::new("A", "ArialMT", 40.0);
    doc.style.fill_color = [0.0, 1.0, 0.0, 0.0];
    doc.style.stroke_off_color = Some([0.0, 0.0, 1.0, 1.0]);
    doc.style.stroke_width = 4.0;
    let mut layout = layout_text(&mut fonts, &doc);
    let mut run = |attrs: &[(&str, Value)]| {
        let group = prim(PrimType::TEXT_ANIMATOR, attrs);
        apply_animators(&mut layout, &[group], TextAnchor::default());
        layout.styles[0].paint
    };
    let red = Value::Color([1.0, 0.0, 0.0, 1.0]);
    for alone in [
        ("animator:fill_color", red.clone()),
        ("animator:stroke_color", red),
        ("animator:stroke_width", 3.0.into()),
        ("animator:stroke_opacity", 100.0.into()),
    ] {
        let paint = run(std::slice::from_ref(&alone));
        assert!(
            paint.fill.is_none() && paint.stroke.is_none(),
            "{alone:?}: {paint:?}"
        );
    }
    let fill = run(&[("animator:fill_opacity", 50.0.into())]).fill.unwrap();
    assert!(fill[1] > 0.99 && (fill[3] - 0.5).abs() < 1e-6, "{fill:?}");
    let stroke = run(&[
        ("animator:stroke_opacity", 100.0.into()),
        ("animator:stroke_width", 3.0.into()),
    ])
    .stroke
    .unwrap();
    assert_eq!(
        (stroke.width, stroke.color[2], stroke.color[3]),
        (3.0, 1.0, 1.0)
    );
}

/// Line Anchor 100% (AE-TXT-064): the line grows from its end, so the last
/// character stays where it was and the first moves back.
#[test]
fn line_anchor_keeps_its_share_of_the_line_in_place() {
    let mut fonts = FontSystem::new();
    let mut layout = layout_text(&mut fonts, &TextDocument::new("AB", "ArialMT", 40.0));
    let mut group = prim(
        PrimType::TEXT_ANIMATOR,
        &[
            ("animator:tracking", 10.0.into()),
            ("animator:line_anchor", 100.0.into()),
        ],
    );
    group.children = vec![selector("characters", 0.0, 2.0, 0.0)].into();
    apply_animators(
        &mut layout,
        std::slice::from_ref(&group),
        TextAnchor::default(),
    );
    let dx: Vec<f64> = layout
        .styles
        .iter()
        .zip(&layout.chars)
        .map(|(s, c)| (s.transform * c.origin).x - c.origin.x)
        .collect();
    assert_eq!(dx, [-10.0, 0.0]);
}

/// Tracking Type says on which side of a character its space goes, and without
/// a Line Anchor a line grows away from the side it is aligned to (AE 26.2.1:
/// the edges of "HH" in Arial at 100 pixels with a Tracking Amount of 100 on
/// both characters, the first and the second).
#[test]
fn tracking_type_and_alignment_place_the_space_as_ae_does() {
    let mut fonts = FontSystem::new();
    if !matches!(fonts.resolve("ArialMT"), bae_text::FontMatch::Found(_)) {
        return;
    }
    let (both, first, second) = ((0.0, 2.0), (0.0, 1.0), (1.0, 2.0));
    for (align, kind, anchor, selected, want) in [
        ("left", None, None, both, [8.01, 236.38]),
        ("left", None, None, first, [8.01, 186.38]),
        ("left", Some("before"), None, first, [8.01, 136.38]),
        ("left", Some("before"), None, second, [8.01, 236.38]),
        ("left", Some("after"), None, first, [8.01, 236.38]),
        ("left", Some("after"), None, second, [8.01, 136.38]),
        ("center", None, None, both, [-114.21, 114.16]),
        ("center", None, None, first, [-89.21, 89.16]),
        ("center", Some("before"), None, first, [-64.21, 64.16]),
        ("center", Some("after"), None, first, [-114.21, 114.16]),
        ("right", None, None, both, [-236.43, -8.06]),
        ("right", Some("before"), None, second, [-236.43, -8.06]),
        // With a Line Anchor of its own.
        ("left", None, Some(50.0), both, [-41.99, 186.38]),
        ("center", Some("after"), Some(0.0), first, [-64.21, 164.16]),
        ("right", None, Some(0.0), both, [-136.43, 91.94]),
        (
            "right",
            Some("before"),
            Some(50.0),
            second,
            [-186.43, 41.94],
        ),
    ] {
        let mut doc = TextDocument::new("HH", "ArialMT", 100.0);
        doc.paragraph.justification = align.into();
        let mut attrs = vec![("animator:tracking", Value::Float(100.0))];
        attrs.extend(kind.map(|k| ("animator:tracking_type", Value::Enum(k.into()))));
        attrs.extend(anchor.map(|a| ("animator:line_anchor", Value::Float(a))));
        let mut group = prim(PrimType::TEXT_ANIMATOR, &attrs);
        group.children = vec![selector("characters", selected.0, selected.1, 0.0)].into();
        let mut layout = layout_text(&mut fonts, &doc);
        apply_animators(&mut layout, &[group], TextAnchor::default());
        let r = layout.source_rect().unwrap();
        let near = (r.x0 - want[0]).abs() < 0.1 && (r.x1 - want[1]).abs() < 0.1;
        assert!(
            near,
            "{align} {kind:?} {anchor:?} {selected:?}: {} .. {}, AE {want:?}",
            r.x0, r.x1
        );
    }
}

/// Justified paragraphs grow to both sides, their last lines too.
#[test]
fn tracking_grows_justified_lines_from_their_middle() {
    let mut fonts = FontSystem::new();
    if !matches!(fonts.resolve("ArialMT"), bae_text::FontMatch::Found(_)) {
        return;
    }
    for (align, text, width, want) in [
        ("justify_last_left", "H H H H", 300.0, [-241.99, 241.94]),
        ("justify_last_left", "H H", 400.0, [-241.99, 14.16]),
        ("justify_last_center", "H H", 400.0, [-128.10, 128.05]),
        ("justify_last_right", "H H", 400.0, [-14.21, 241.94]),
        ("justify_all", "H H", 400.0, [-241.99, 241.94]),
    ] {
        let mut doc = TextDocument::new(text, "ArialMT", 100.0);
        doc.paragraph.justification = align.into();
        doc.box_size = Some([width, 300.0]);
        doc.box_position = Some([-width / 2.0, -150.0]);
        let group = prim(
            PrimType::TEXT_ANIMATOR,
            &[("animator:tracking", Value::Float(50.0))],
        );
        let mut layout = layout_text(&mut fonts, &doc);
        apply_animators(&mut layout, &[group], TextAnchor::default());
        let r = layout.source_rect().unwrap();
        let near = (r.x0 - want[0]).abs() < 0.1 && (r.x1 - want[1]).abs() < 0.1;
        assert!(near, "{align} {text}: {} .. {}, AE {want:?}", r.x0, r.x1);
    }
}

/// Variable Font Axes (AE: Font Axis, an offset from the font's own value):
/// STIX Two Text's Weight moved by +200 on the second half (a Range Selector
/// from 50 %) makes those characters heavier and wider; the first half keeps
/// its advances, and 0 changes nothing.
#[test]
fn font_axis_offsets_reshape_the_selected_characters() {
    let mut fonts = FontSystem::new();
    if fonts.axes("STIX Two Text").is_empty() {
        return;
    }
    let doc = TextDocument::new("HHHH", "STIX Two Text", 60.0);
    let shape = |fonts: &mut FontSystem, weight: f64| {
        let mut group = prim(
            PrimType::TEXT_ANIMATOR,
            &[("animator:axis:wght", weight.into())],
        );
        group.children = vec![prim(
            PrimType::TEXT_SELECTOR,
            &[("start", 50.0.into()), ("end", 100.0.into())],
        )]
        .into();
        bae_text::animator::layout_animated(fonts, &doc, &[group])
    };
    let advances = |l: &TextLayout| l.chars.iter().map(|c| c.advance).collect::<Vec<_>>();
    let plain = shape(&mut fonts, 0.0);
    let bold = shape(&mut fonts, 200.0);
    let (a, b) = (advances(&plain), advances(&bold));
    assert!(
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3,
        "{a:?} {b:?}"
    );
    assert!(b[2] > a[2] + 1.0 && b[3] > a[3] + 1.0, "{a:?} {b:?}");
    // The heavier glyphs come in a run with their own coordinates.
    let coords: Vec<&Vec<i16>> = bold.runs.iter().map(|r| &r.normalized_coords).collect();
    assert!(coords.windows(2).any(|w| w[0] != w[1]), "{coords:?}");
}

/// Animated text is shaped once per document (the font system keeps it):
/// frame after frame, with the animators' values changing, the layout is the
/// one shaping the document anew gives.
#[test]
fn animated_layouts_of_a_kept_shape_are_the_ones_shaped_anew() {
    let mut fonts = FontSystem::new();
    let doc = TextDocument::new("动效预览 Motion 07", "Arial", 56.0);
    let frame = |offset: f64| {
        let mut group = prim(
            PrimType::TEXT_ANIMATOR,
            &[("animator:rotation", 40.0.into())],
        );
        group.children = vec![selector("characters", 0.0, 0.3, offset)].into();
        [group]
    };
    for offset in [0.0, 0.125, 0.4, 0.8, 0.125] {
        let groups = frame(offset);
        let kept = bae_text::animator::layout_animated(&mut fonts, &doc, &groups);
        // A locale change drops what the font system keeps: shaped anew.
        let locale = fonts.locale().to_owned();
        fonts.set_locale(&locale);
        let anew = bae_text::animator::layout_animated(&mut fonts, &doc, &groups);
        assert_eq!(kept, anew, "offset {offset}");
        assert_eq!(kept.bounds(true), anew.bounds(true));
    }
    // Another document is not the kept one.
    let other = TextDocument::new("Motion 08", "Arial", 56.0);
    let groups = frame(0.0);
    let a = bae_text::animator::layout_animated(&mut fonts, &other, &groups);
    let b = bae_text::animator::layout_animated(&mut fonts, &doc, &groups);
    assert_ne!(a.chars.len(), b.chars.len());
}

/// What a character shrinks to under a 0% scale: where it turns.
#[cfg(target_os = "macos")]
fn pivots(
    text: &str,
    size: f64,
    style: impl Fn(&mut TextDocument),
    at: TextAnchor,
) -> Vec<[f64; 2]> {
    let mut doc = TextDocument::new(text, "ArialMT", size);
    style(&mut doc);
    let mut group = prim(
        PrimType::TEXT_ANIMATOR,
        &[("animator:scale", Value::Vec3([0.0; 3]))],
    );
    group.children = vec![selector("characters", 0.0, 100.0, 0.0)].into();
    let layout = bae_text::animator::layout_anchored(&mut FontSystem::new(), &doc, &[group], at);
    layout
        .styles
        .iter()
        .zip(&layout.chars)
        .filter(|(_, c)| c.kind == bae_text::CharKind::Glyph)
        .map(|(s, _)| {
            let t = s.transform.translation();
            [t.x, t.y]
        })
        .collect()
}

/// AE 26.2.1's pivots by Anchor Point Grouping and Grouping Alignment, in
/// Arial (measured from characters drawn at 10%; the text starts at 0, 0).
#[test]
#[cfg(target_os = "macos")]
fn anchor_point_grouping_matches_ae() {
    use bae_model::AnchorGrouping::{All, Character, Line, Word};
    let at = |grouping, x, y| TextAnchor {
        grouping,
        alignment: [x, y],
    };
    let plain = |_: &mut TextDocument| {};
    let check = |got: Vec<[f64; 2]>, want: &[[f64; 2]]| {
        let close = got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(g, w)| (g[0] - w[0]).abs() < 0.25 && (g[1] - w[1]).abs() < 0.25);
        assert!(close, "{got:?}, AE {want:?}");
    };
    check(
        pivots("H", 100.0, plain, at(Character, 0.0, 0.0)),
        &[[36.1, 0.0]],
    );
    check(
        pivots("H", 100.0, plain, at(Character, 100.0, 100.0)),
        &[[72.2, 85.8]],
    );
    check(
        pivots("H", 50.0, plain, at(Character, 0.0, -100.0)),
        &[[18.05, -42.9]],
    );
    let tall = |d: &mut TextDocument| d.style.vertical_scale = 300.0;
    check(
        pivots("H", 50.0, tall, at(Character, 0.0, 100.0)),
        &[[18.05, 128.7]],
    );
    // Tracking after a character is not part of it, nor of its word.
    let tracked = |d: &mut TextDocument| d.style.tracking = 200.0;
    let own = [[21.67, 0.0], [63.67, 0.0], [105.67, 0.0]];
    check(pivots("HIH", 60.0, tracked, at(Character, 0.0, 0.0)), &own);
    check(
        pivots("HIH", 60.0, tracked, at(Word, 100.0, 0.0)),
        &[[127.33, 0.0]; 3],
    );
    // Nor is kerning: each letter's own middle, however close the next is.
    check(
        pivots("AVA", 100.0, plain, at(Character, 0.0, 0.0)),
        &[[33.35, 0.0], [92.63, 0.0], [151.9, 0.0]],
    );
    let words = pivots("HI  HHH ", 60.0, plain, at(Word, 0.0, 50.0));
    let (a, b) = ([30.0, 25.8], [158.35, 25.8]);
    check(words, &[a, a, b, b, b]);
    let lines = pivots("HI HHH\nHH", 60.0, plain, at(Line, 100.0, 0.0));
    let (a, b) = ([206.67, 0.0], [86.67, 72.0]);
    check(lines, &[a, a, a, a, a, b, b]);
    // All: the box of what is drawn.
    let all = |x, y| pivots("HI HHH\nHH", 60.0, plain, at(All, x, y));
    check(all(0.0, 0.0), &[[103.35, 14.5]; 7]);
    check(all(100.0, 100.0), &[[201.8, 72.0]; 7]);
}

/// Character Alignment (AE 26.2.1): a replaced character sits in the room of
/// the one it stands for, at its left, middle or right, and the characters
/// around it stay; Adjust Kerning gives it its own room. Of two animators the
/// first that changed it says how; the second changes what the first made.
#[test]
fn replaced_characters_sit_in_the_room_of_the_original() {
    let mut fonts = FontSystem::new();
    let plain = |fonts: &mut FontSystem, text: &str| {
        layout_text(fonts, &TextDocument::new(text, "ArialMT", 100.0))
    };
    let (original, wide) = (plain(&mut fonts, "HiH"), plain(&mut fonts, "W"));
    let wider = wide.chars[0].advance - original.chars[1].advance;
    assert!(wider > 10.0);
    let doc = TextDocument::new("HiH", "ArialMT", 100.0);
    let mut run = |animators: &[&[(&str, Value)]]| {
        let groups: Vec<_> = animators
            .iter()
            .map(|attrs| {
                let mut g = prim(PrimType::TEXT_ANIMATOR, attrs);
                g.children = vec![selector("characters", 1.0, 2.0, 0.0)].into();
                g
            })
            .collect();
        let l = bae_text::animator::layout_animated(&mut fonts, &doc, &groups);
        let x = |i: usize| {
            l.runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .find(|g| g.char_index == i)
                .map_or(f64::NAN, |g| f64::from(g.x))
        };
        [x(0), x(1), x(2)]
    };
    let to = |v: char| {
        (
            "animator:character_value",
            Value::Float(f64::from(v as u32)),
        )
    };
    let how = |v: &str| ("animator:character_alignment", Value::Enum(v.into()));
    let at = original.chars[1].origin.x;
    let end = original.chars[2].origin.x;
    for (alignment, x, next) in [
        ("left_or_top", at, end),
        ("center", at - wider / 2.0, end),
        ("right_or_bottom", at - wider, end),
        ("adjust_kerning", at, end + wider),
    ] {
        let got = run(&[&[to('W'), how(alignment)]]);
        for (got, want) in got.into_iter().zip([0.0, x, next]) {
            assert!((got - want).abs() < 0.05, "{alignment}: {got} not {want}");
        }
        // The next animator makes an X of it, where the W was.
        let shift = [("animator:character_offset", 1.0.into()), how("center")];
        let again = run(&[&[to('W'), how(alignment)], &shift]);
        for (got, want) in again.into_iter().zip([0.0, x, next]) {
            assert!(
                (got - want).abs() < 0.05,
                "{alignment}, again: {got} not {want}"
            );
        }
    }
}

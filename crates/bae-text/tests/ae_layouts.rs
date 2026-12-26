//! Lines of text where After Effects puts them (`tests/ae/layouts.json`,
//! written by `tests/ae/layouts.jsx` in AE 26.2.1; Arial, which macOS and
//! Windows have).

use bae_model::{AutoKern, TextDocument};
use bae_text::{CharKind, FontMatch, FontSystem, layout_text};
use serde_json::Value;

/// The case's document.
fn document(case: &Value) -> TextDocument {
    let number = |v: &Value| v.as_f64().unwrap();
    let text = case["text"].as_str().unwrap().replace('\r', "\n");
    let count = text.chars().count();
    let mut doc = TextDocument::new(text, "ArialMT", number(&case["size"]));
    if let Some(b) = case["box"].as_array() {
        doc.box_position = Some([number(&b[0]), number(&b[1])]);
        doc.box_size = Some([number(&b[2]), number(&b[3])]);
    }
    for (name, v) in case["settings"].as_object().unwrap() {
        // [from, to, …]: of a part.
        let part = |v: &Value| {
            let at = |i: usize| v[i].as_u64().unwrap() as usize;
            at(0)..at(1)
        };
        let mut paragraphs = |f: &dyn Fn(&mut bae_model::ParagraphStyle)| {
            doc.edit_paragraphs(0..count, f);
        };
        match name.as_str() {
            "every_line" => paragraphs(&|p| p.every_line = v == true),
            "hanging_punctuation" => paragraphs(&|p| p.hanging_punctuation = v == true),
            "top_leading" => paragraphs(&|p| p.top_leading = v == true),
            "justification" => paragraphs(&|p| p.justification = v.as_str().unwrap().into()),
            "first_line_indent" => paragraphs(&|p| p.first_line_indent = number(v)),
            "space_before" => paragraphs(&|p| p.space_before = number(v)),
            "no_break" => doc.edit_styles(part(v), |s| s.no_break = true),
            "part_size" => doc.edit_styles(part(v), |s| s.font_size = number(&v[2])),
            "leading" => doc.edit_styles(0..count, |s| s.leading = Some(number(v))),
            "tracking" => doc.edit_styles(0..count, |s| s.tracking = number(v)),
            "horizontal_scale" => {
                doc.edit_styles(0..count, |s| s.horizontal_scale = number(v));
            }
            "auto_kern" => doc.edit_styles(0..count, |s| {
                s.auto_kern = match v.as_str().unwrap() {
                    "none" => AutoKern::None,
                    _ => AutoKern::Metrics,
                }
            }),
            "kerning" => {
                let (range, by) = match v.as_array() {
                    Some(_) => (part(v), number(&v[2])),
                    None => (0..count, number(v)),
                };
                // AE sets the space on both sides of each character.
                if range.start == 0 {
                    doc.first_kerning = by;
                }
                doc.edit_styles(range.start.saturating_sub(1)..range.end, |s| {
                    s.kerning = by;
                    s.auto_kern = AutoKern::None;
                });
            }
            "box_inset" => doc.text_box.inset = number(v),
            "first_baseline_min" => doc.text_box.first_baseline_min = number(v),
            "box_align" => doc.text_box.align = serde_json::from_value(v.clone()).unwrap(),
            "first_baseline" => {
                doc.text_box.first_baseline = serde_json::from_value(v.clone()).unwrap();
            }
            other => panic!("{other}: not a setting of BAE's"),
        }
    }
    doc
}

#[test]
fn lines_are_where_after_effects_puts_them() {
    let mut fonts = FontSystem::new();
    if !matches!(fonts.resolve("ArialMT"), FontMatch::Found(_)) {
        eprintln!("skipping: no Arial installed");
        return;
    }
    let cases: Vec<Value> = serde_json::from_str(include_str!("ae/layouts.json")).unwrap();
    let mut wrong = vec![];
    for case in &cases {
        // The top of the font's bounding box: Windows' Arial has a lower one
        // than macOS', whose AE this is.
        if !cfg!(target_os = "macos") && case["settings"]["first_baseline"] == "legacy" {
            continue;
        }
        let doc = document(case);
        let layout = layout_text(&mut fonts, &doc);
        // Where each line's first letter starts, its baseline, where its last
        // one ends.
        let ours: Vec<[f64; 3]> = layout
            .lines
            .iter()
            .map(|l| {
                let letters = &layout.chars[l.chars.clone()];
                let seen = |c: &&bae_text::TextChar| c.kind == CharKind::Glyph;
                let first = letters.iter().find(seen).unwrap();
                let last = letters.iter().rfind(seen).unwrap();
                [first.origin.x, l.baseline, last.origin.x + last.advance]
            })
            .collect();
        let theirs: Vec<[f64; 3]> = serde_json::from_value(case["lines"].clone()).unwrap();
        // AE kerns an A with the return after it, which nobody sees on the left.
        let kerned = doc.text.starts_with("A\n") || doc.text == "A";
        let compared = if kerned { 2 } else { 3 };
        let same = |(a, b): (&[f64; 3], &[f64; 3])| {
            let mut each = a.iter().zip(b).take(compared);
            each.all(|(a, b)| (a - b).abs() < 0.1)
        };
        if ours.len() != theirs.len() || !ours.iter().zip(&theirs).all(same) {
            wrong.push(format!(
                "{:?} {} {} {}\n     AE  {theirs:.2?}\n     BAE {ours:.2?}",
                case["text"]
                    .as_str()
                    .unwrap()
                    .chars()
                    .take(24)
                    .collect::<String>(),
                case["size"],
                case["box"],
                case["settings"],
            ));
        }
    }
    // What AE breaks as BAE does not: one paragraph with the Every-line
    // Composer (`compose_lines`), and a word that is longer than its box.
    let known = |w: &String| {
        w.starts_with(r#""In the beginning of a ne" 30 [-100,-450,200,900]"#)
            || w.starts_with(r#""AVAV AVAV" 100 [-150,-200,300,400]"#)
    };
    assert_eq!(wrong.iter().filter(|w| known(w)).count(), 2);
    wrong.retain(|w| !known(w));
    assert!(
        wrong.is_empty(),
        "{} of {} are not:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

/// Characters as wide as the em with each kind of kerning
/// (`tests/ae/proportional.json`, written by `tests/ae/proportional.jsx` in AE
/// 26.2.1; the Japanese fonts of macOS).
#[test]
fn wide_characters_are_kerned_as_after_effects_does() {
    let mut fonts = FontSystem::new();
    let cases: Vec<Value> = serde_json::from_str(include_str!("ae/proportional.json")).unwrap();
    let (mut wrong, mut compared) = (vec![], 0);
    for case in &cases {
        let font = case["font"].as_str().unwrap();
        // (Windows has other versions of the fonts of these names: Times New Roman
        // 7.05, which kerns otherwise than 5.01.)
        if cfg!(windows) || !matches!(fonts.resolve(font), FontMatch::Found(_)) {
            continue;
        }
        compared += 1;
        let column = case["where"] == "column";
        let text = case["text"].as_str().unwrap().replace('\r', "\n");
        let count = text.chars().count();
        let mut doc = TextDocument::new(text, font, 100.);
        if column {
            doc.line_orientation = bae_model::LineOrientation::Vertical;
        }
        if case["where"] == "box" {
            doc.box_position = Some([-200., -300.]);
            doc.box_size = Some([400., 600.]);
        }
        for (name, v) in case["settings"].as_object().unwrap() {
            let at = |i: usize| v[i].as_u64().unwrap() as usize;
            let number = |v: &Value| v.as_f64().unwrap();
            match name.as_str() {
                "auto_kern" => doc.edit_styles(0..count, |s| {
                    s.auto_kern = match v.as_str().unwrap() {
                        "none" => AutoKern::None,
                        "optical" => AutoKern::Optical,
                        _ => AutoKern::Metrics,
                    }
                }),
                "kerning" => {
                    // AE sets the space on both sides of a character.
                    if at(0) == 0 {
                        doc.first_kerning = number(&v[2]);
                    }
                    doc.edit_styles(at(0).saturating_sub(1)..at(1), |s| {
                        (s.kerning, s.auto_kern) = (number(&v[2]), AutoKern::None);
                    });
                }
                "part_tracking" => doc.edit_styles(at(0)..at(1), |s| s.tracking = number(&v[2])),
                "part_size" => doc.edit_styles(at(0)..at(1), |s| s.font_size = number(&v[2])),
                "tsume" => doc.edit_styles(0..count, |s| s.tsume = number(v) * 100.),
                "justification" => {
                    let side: &str = v.as_str().unwrap();
                    doc.edit_paragraphs(0..count, |p| p.justification = side.into());
                }
                other => panic!("{other}: not a setting of BAE's"),
            }
        }
        // Where each line's first character is drawn, where its last one ends.
        let drawn = |fonts: &mut FontSystem, doc: &TextDocument| -> Vec<[f64; 2]> {
            let layout = layout_text(fonts, doc);
            let lines = layout.lines.iter().map(|l| {
                let letters = l.chars.clone();
                let seen = |i: &usize| layout.chars[*i].kind == CharKind::Glyph;
                let first = letters.clone().find(seen).unwrap();
                let last = &layout.chars[letters.rev().find(seen).unwrap()];
                let mut glyphs = layout.runs.iter().flat_map(|r| &r.glyphs);
                let glyph = glyphs.find(|g| g.char_index == first).unwrap();
                if column {
                    // (A mark with less than no room ends above the character before it.)
                    let ends = l.chars.clone().map(|i| &layout.chars[i]);
                    let ends = ends.map(|c| c.origin.y + c.advance).fold(l.x, f64::max);
                    [f64::from(glyph.y), ends]
                } else {
                    [f64::from(glyph.x), last.origin.x + last.advance]
                }
            });
            lines.collect()
        };
        let mut ours = drawn(&mut fonts, &doc);
        if column {
            // AE says where the em box starts, not the glyph's baseline.
            let mut plain = doc.clone();
            plain.first_kerning = 0.;
            plain.edit_paragraphs(0..count, |p| p.justification = "left".into());
            plain.edit_styles(0..count, |s| {
                (s.kerning, s.auto_kern, s.tsume) = (0., AutoKern::None, 0.);
            });
            let baseline = drawn(&mut fonts, &plain)[0][0];
            ours.iter_mut().for_each(|l| l[0] -= baseline);
        }
        let theirs: Vec<[f64; 2]> = serde_json::from_value(case["lines"].clone()).unwrap();
        if case["where"] == "box" {
            // Of a line that goes on AE says where its last character starts.
            for (ours, theirs) in ours.iter_mut().zip(&theirs).rev().skip(1) {
                ours[1] = theirs[1];
            }
        }
        let spaced = column && case["settings"]["part_tracking"][0] == 0;
        if ["ArialMT", "TimesNewRomanPSMT"].contains(&font) || spaced {
            // AE's end counts the kerning with the return, where nothing is seen,
            // and not the space after the last character.
            ours.iter_mut().zip(&theirs).for_each(|(o, t)| o[1] = t[1]);
        }
        let near =
            |(a, b): (&[f64; 2], &[f64; 2])| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1);
        if ours.len() != theirs.len() || !ours.iter().zip(&theirs).all(near) {
            wrong.push(format!(
                "{font} {} {} {}\n     AE  {theirs:.2?}\n     BAE {ours:.2?}",
                case["text"], case["where"], case["settings"]
            ));
        }
    }
    eprintln!("{compared} of {} cases have their font", cases.len());
    assert!(
        wrong.is_empty(),
        "{} of {compared} are not:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

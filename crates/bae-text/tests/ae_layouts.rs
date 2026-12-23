//! Lines of text where After Effects puts them (`tests/ae/layouts.json`,
//! written by `tests/ae/layouts.jsx` in AE 26.2.1; Arial, which macOS and
//! Windows have).

use bae_model::{AutoKern, TextDocument};
use bae_text::{CharKind, FontMatch, FontSystem, layout_text};
use serde_json::Value;

/// The case's document; `Err`: the setting BAE does not have.
fn document(case: &Value) -> Result<TextDocument, String> {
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
            other => return Err(other.to_owned()),
        }
    }
    Ok(doc)
}

#[test]
fn lines_are_where_after_effects_puts_them() {
    let mut fonts = FontSystem::new();
    if !matches!(fonts.resolve("ArialMT"), FontMatch::Found(_)) {
        eprintln!("skipping: no Arial installed");
        return;
    }
    let cases: Vec<Value> = serde_json::from_str(include_str!("ae/layouts.json")).unwrap();
    let (mut wrong, mut without) = (vec![], std::collections::BTreeMap::new());
    for case in &cases {
        let doc = match document(case) {
            Ok(doc) => doc,
            Err(setting) => {
                *without.entry(setting).or_insert(0) += 1;
                continue;
            }
        };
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
        let same =
            |(a, b): (&[f64; 3], &[f64; 3])| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1);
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
    println!("not in BAE yet: {without:?}");
    // The one of these that AE breaks as BAE does not (`compose_lines`).
    let known = |w: &String| w.starts_with(r#""In the beginning of a ne" 30 [-100,-450,200,900]"#);
    assert_eq!(wrong.iter().filter(|w| known(w)).count(), 1);
    wrong.retain(|w| !known(w));
    assert!(
        wrong.is_empty(),
        "{} of {} are not:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

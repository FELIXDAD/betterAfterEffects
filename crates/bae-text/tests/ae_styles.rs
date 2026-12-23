//! `sourceRectAtTime` of styled text in AE 26.2.1 (`ae/text_styles.json`: 100 px
//! Arial unless a row says otherwise): scripts, small capitals, faux styles, tsume,
//! alignment and indents, with and without a box.

use bae_model::{BaselineOption, TextDocument};
use bae_text::{FontSystem, layout_text};
use serde_json::Value;

#[test]
fn styled_text_is_as_large_and_where_ae_has_it() {
    let rows: Vec<Value> = serde_json::from_str(include_str!("ae/text_styles.json")).unwrap();
    let mut fonts = FontSystem::new();
    let mut off = Vec::new();
    let mut checked = 0;
    for row in &rows {
        let set = row["set"].as_object().unwrap();
        let font = set.get("font").and_then(Value::as_str).unwrap_or("ArialMT");
        if !matches!(fonts.resolve(font), bae_text::FontMatch::Found(_)) {
            continue; // not on this machine
        }
        // Windows' Arial and Times have small capitals of their own; the numbers
        // are of the Mac's, which do not.
        if cfg!(windows) && set.get("caps").and_then(|v| v.as_f64()) == Some(1.0) {
            continue;
        }
        let mut doc = TextDocument::new(row["text"].as_str().unwrap(), font, 100.0);
        for (key, v) in set {
            let n = v.as_f64().unwrap_or_default();
            let on = v.as_bool().unwrap_or_default();
            let (s, p) = (&mut doc.style, &mut doc.paragraph);
            match key.as_str() {
                "font" => {}
                "fontSize" => s.font_size = n,
                "tracking" => s.tracking = n,
                "baselineShift" => s.baseline_shift = n,
                "horizontalScale" => s.horizontal_scale = n * 100.0,
                "verticalScale" => s.vertical_scale = n * 100.0,
                "tsume" => s.tsume = n * 100.0,
                "fauxBold" => s.faux_bold = on,
                "fauxItalic" => s.faux_italic = on,
                "caps" => (s.small_caps, s.all_caps) = (n == 1.0, n >= 2.0),
                "base" => {
                    s.baseline_option = match n as u32 {
                        1 => BaselineOption::Superscript,
                        2 => BaselineOption::Subscript,
                        _ => BaselineOption::Normal,
                    };
                }
                "just" => {
                    let names = [
                        "left",
                        "right",
                        "center",
                        "justify_last_left",
                        "justify_last_right",
                        "justify_last_center",
                        "justify_all",
                    ];
                    p.justification = names[n as usize].into();
                }
                "startIndent" => p.left_indent = n,
                "endIndent" => p.right_indent = n,
                "firstLineIndent" => p.first_line_indent = n,
                "spaceBefore" => p.space_before = n,
                "spaceAfter" => p.space_after = n,
                other => panic!("{other}"),
            }
        }
        if let Some(size) = row["box"].as_array() {
            let [w, h] = [&size[0], &size[1]].map(|v| v.as_f64().unwrap());
            doc.box_size = Some([w, h]);
            doc.box_position = Some([-w / 2.0, -h / 2.0]);
        }
        let ours = layout_text(&mut fonts, &doc).source_rect().unwrap();
        let ours = [ours.x0, ours.y0, ours.width(), ours.height()];
        let ae: Vec<f64> = serde_json::from_value(row["rect"].clone()).unwrap();
        checked += 1;
        let far = ours.iter().zip(&ae).map(|(a, b)| (a - b).abs());
        let far = far.fold(0.0, f64::max);
        // PingFang leans a third of a pixel less.
        if far > 0.4 {
            off.push(format!(
                "{far:.2} {} {set:?} ours {ours:.2?} AE {ae:?}",
                row["text"]
            ));
        }
    }
    assert!(
        off.is_empty(),
        "{} of {checked}:\n{}",
        off.len(),
        off.join("\n")
    );
}

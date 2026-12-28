//! What the Type menu does to whole texts: they get a box or lose it, their boxes have options, they
//! are filled with something to look at.
// Covers in part: `ai:menu/point-area`: not of vertical text, not compared with Illustrator in a window yet
// Covers in part: `ai:menu/area-type-options`: no rows and columns, no fixed first baseline, not compared with Illustrator in a window yet
// Covers in part: `ai:menu/#1936292367`: not compared with Illustrator in a window yet
// Covers in part: `ai:menu/#391`: other words than Illustrator's

use bae_model::{BoxAlign, FirstBaseline, LineOrientation, PrimPath, Stage, TextDocument};
use bae_text::{FontSystem, TextLayout, layout_text};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::fonts::with_fonts;
use bae_ui_panels::table::{Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::edits::{as_one, text_of};
use crate::i18n::tr;
use crate::state;

const OPTIONS: &str = "ai.area_type";
/// What the two dialogs run.
pub const COMMANDS: &[&str] = &["text.area_options", "text.size"];

/// What of the dialog nobody does anything with yet.
const LATER: &[&str] = &[
    "rows",
    "row_span",
    "rows_fixed",
    "row_gutter",
    "columns",
    "column_span",
    "columns_fixed",
    "column_gutter",
    "flow",
    "auto_size",
];

pub fn is_missing(window: &str, control: &str) -> bool {
    window == OPTIONS && LATER.contains(&control)
}

pub fn has_choice(window: &str, control: &str, choice: &str) -> bool {
    (window, control, choice) != (OPTIONS, "first_baseline", "fixed")
}

/// The texts in what is selected.
fn selected(stage: &Stage, selection: &[PrimPath]) -> Vec<(PrimPath, TextDocument)> {
    let mut texts = Vec::new();
    for art in selection {
        crate::type_panels::texts(stage, art, &mut texts);
    }
    let with = |art: PrimPath| Some((art.clone(), text_of(stage, &art)?));
    texts.into_iter().filter_map(with).collect()
}

const FIRST: &[(FirstBaseline, &str)] = &[
    (FirstBaseline::Ascent, "ascent"),
    (FirstBaseline::CapHeight, "cap_height"),
    (FirstBaseline::Leading, "leading"),
    (FirstBaseline::XHeight, "x_height"),
    (FirstBaseline::EmBox, "em_box"),
    (FirstBaseline::Legacy, "legacy"),
];

const ALIGN: &[(BoxAlign, &str)] = &[
    (BoxAlign::Top, "top"),
    (BoxAlign::Center, "center"),
    (BoxAlign::Bottom, "bottom"),
    (BoxAlign::Justify, "justify"),
];

fn named<T: PartialEq + Copy>(all: &[(T, &str)], of: T) -> Shown {
    let name = all.iter().find(|(is, _)| *is == of);
    Shown::Text(name.map_or("", |(_, name)| name).to_owned())
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    let selection = || state::of(cx.resources).lock().selection(cx.stage);
    if window.id == "ai.other_size" {
        let texts = selected(cx.stage, &selection());
        if let Some((_, text)) = texts.first() {
            values.insert("size", Shown::Number(text.style.font_size));
        }
    }
    if window.id != OPTIONS {
        return;
    }
    let texts = selected(cx.stage, &selection());
    let Some((size, text)) = texts.iter().find_map(|(_, t)| Some((t.box_size?, t))) else {
        return;
    };
    let own = &text.text_box;
    values.insert("width", Shown::Number(size[0]));
    values.insert("height", Shown::Number(size[1]));
    values.insert("inset", Shown::Number(own.inset));
    values.insert("first_min", Shown::Number(own.first_baseline_min));
    values.insert("first_baseline", named(FIRST, own.first_baseline));
    values.insert("horizontal", named(ALIGN, own.align));
}

pub fn runs(
    command: &str,
    values: &Map<String, Json>,
    selection: &[PrimPath],
) -> Option<Invocation> {
    if selection.is_empty() {
        return None;
    }
    let number = |id: &str| values.get(id).and_then(Json::as_f64);
    if command == "text.size" {
        let style = json!({ "font_size": number("size")? });
        let params = json!({"objects": selection, "style": style});
        return Some(Invocation::with_params("art.set_text_style", params));
    }
    let mut params = json!({
        "objects": selection,
        "width": number("width"),
        "height": number("height"),
        "inset": number("inset"),
        "first_baseline_min": number("first_min"),
    });
    let text = |id: &str| values.get(id).and_then(Json::as_str);
    if let Some(first) = FIRST
        .iter()
        .find(|(_, n)| Some(*n) == text("first_baseline"))
    {
        params["first_baseline"] = json!(first.0);
    }
    if let Some(align) = ALIGN.iter().find(|(_, n)| Some(*n) == text("horizontal")) {
        params["align"] = json!(align.0);
    }
    Some(Invocation::with_params("art.set_text_box", params))
}

/// Convert Type: what is in a box becomes lines that end where they do there, the others get a box
/// that is as large as they are.
pub fn convert(cx: &mut PanelContext<'_>, selection: &[PrimPath]) {
    let along = |art: &PrimPath| {
        let view = cx.stage.prim(art);
        let kind = view.and_then(|v| v.value("text:kind")?.as_str().map(str::to_owned));
        kind.as_deref() == Some("path")
    };
    let mut texts = selected(cx.stage, selection);
    texts.retain(|(art, text)| {
        !along(art) && text.line_orientation != LineOrientation::Vertical && !text.text.is_empty()
    });
    let converted = with_fonts(|fonts| {
        let one = |(art, text): &(PrimPath, TextDocument)| {
            let (source, by) = match text.box_size {
                Some(_) => to_lines(fonts, text)?,
                None => (to_box(fonts, text)?, [0.0; 2]),
            };
            Some(json!({"art": art, "source": source, "move": by}))
        };
        texts.iter().filter_map(one).collect::<Vec<_>>()
    });
    if let Some(texts) = converted.filter(|t| !t.is_empty()) {
        cx.invoke_with("art.convert_text", json!({ "texts": texts }));
    }
}

/// `text` without its box, and how far its first line begins from where that said it does.
fn to_lines(fonts: &mut FontSystem, text: &TextDocument) -> Option<(TextDocument, [f64; 2])> {
    let layout = layout_text(fonts, text);
    let first = layout.lines.first()?;
    let box_ = text.box_position.unwrap_or_default();
    let width = text.box_size?[0];
    let across = match text.paragraph.justification.as_str() {
        j if j.contains("center") => width / 2.0,
        j if j.contains("right") => width - text.text_box.inset,
        _ => text.text_box.inset,
    };
    let by = [box_[0] + across, first.baseline];
    // A line that ends because the box does ends with a soft return.
    let mut breaks: Vec<usize> = Vec::new();
    for line in layout.lines.iter().skip(1) {
        if let Some(begins) = layout.chars.get(line.chars.start) {
            breaks.push(begins.source.start);
        }
    }
    let mut new = text.clone();
    let chars: Vec<char> = text.text.chars().collect();
    let ends = |c: &char| matches!(c, '\r' | '\n' | '\u{3}');
    for at in breaks.into_iter().rev() {
        let before = at.checked_sub(1).and_then(|i| chars.get(i));
        if before.is_some_and(|c| !ends(c)) {
            new.replace_range(at..at, "\u{3}");
        }
    }
    (new.box_size, new.box_position) = (None, None);
    new.text_box = Default::default();
    Some((new, by))
}

/// `text` in a box around its lines, which stay where they are.
fn to_box(fonts: &mut FontSystem, text: &TextDocument) -> Option<TextDocument> {
    let was = layout_text(fonts, text);
    let ends = |layout: &TextLayout| {
        let last = layout.lines.last()?;
        Some((layout.lines.first()?.baseline, last.baseline + last.descent))
    };
    let left = was.lines.iter().map(|l| l.x).fold(f64::INFINITY, f64::min);
    let right = was.lines.iter().map(|l| l.x + l.width);
    let right = right.fold(f64::NEG_INFINITY, f64::max);
    let (baseline, _) = ends(&was)?;
    let mut new = text.clone();
    new.text_box = crate::canvas::letters::first_style().text_box;
    // (A little more than the longest line: that is not to end earlier.)
    let width = (right - left).max(1.0) + 0.5;
    (new.box_size, new.box_position) = (Some([width, 1e5]), Some([left, 0.0]));
    let there = layout_text(fonts, &new);
    let (first, bottom) = ends(&there)?;
    new.box_position = Some([left, baseline - first]);
    new.box_size = Some([width, bottom.max(1.0) + 0.5]);
    Some(new)
}

/// Fit Headline: lines in a box that are shorter than it get so much space between their letters
/// that they fill it, and those that are a little longer so much less.
pub fn fit_headline(cx: &mut PanelContext<'_>, selection: &[PrimPath]) {
    let texts = selected(cx.stage, selection);
    let fitted = with_fonts(|fonts| {
        let one = |(art, text): &(PrimPath, TextDocument)| {
            let fitted = headline(fonts, text)?;
            Some(("art.set_text", json!({"art": art, "source": fitted})))
        };
        texts.iter().filter_map(one).collect::<Vec<_>>()
    });
    as_one(cx, fitted.unwrap_or_default());
}

/// `None`: it is in no box, or nothing changes.
fn headline(fonts: &mut FontSystem, text: &TextDocument) -> Option<TextDocument> {
    let wide = text.box_size?[0] - 2.0 * text.text_box.inset;
    // (As long as each paragraph is without the box.)
    let mut free = text.clone();
    (free.box_size, free.box_position) = (None, None);
    let layout = layout_text(fonts, &free);
    let mut new = text.clone();
    for line in &layout.lines {
        let chars = &layout.chars[line.chars.clone()];
        let count = chars.len();
        let (Some(first), Some(last)) = (chars.first(), chars.last()) else {
            continue;
        };
        if count < 2 || line.width <= 0.0 {
            continue;
        }
        let range = first.source.start..last.source.end;
        let size = text.style_at(range.start).font_size;
        let more = (wide - line.width) / (count - 1) as f64 / size * 1000.0;
        // (What would be letters on letters stays in several lines.)
        if more > -100.0 {
            new.edit_styles(range, |style| {
                style.tracking = ((style.tracking + more) * 10.0).round() / 10.0;
            });
        }
    }
    (new != *text).then_some(new)
}

/// Fill With Placeholder Text: a box until it is full, another text with a sentence.
pub fn fill(cx: &mut PanelContext<'_>, selection: &[PrimPath]) {
    let words = tr(PLACEHOLDER);
    let texts = selected(cx.stage, selection);
    let filled = with_fonts(|fonts| {
        let one = |(art, text): &(PrimPath, TextDocument)| {
            let mut new = text.clone();
            let all = new.text.chars().count();
            new.replace_range(0..all, &enough(fonts, text, words));
            Some(("art.set_text", json!({"art": art, "source": new})))
        };
        texts.iter().filter_map(one).collect::<Vec<_>>()
    });
    as_one(cx, filled.unwrap_or_default());
}

/// As many characters of `words`, again and again, as the box of `text` has room for.
fn enough(fonts: &mut FontSystem, text: &TextDocument, words: &str) -> String {
    let sentence = |c: char| matches!(c, '.' | '。');
    if text.box_size.is_none() {
        let end = words.find(sentence);
        let end = end.map_or(words.len(), |at| {
            at + words[at..].chars().next().map_or(0, char::len_utf8)
        });
        return words[..end].to_owned();
    }
    let all: Vec<char> = words.chars().chain([' ']).collect();
    let of = |count: usize| all.iter().cycle().take(count).collect::<String>();
    let mut fits = |count: usize| {
        let mut new = text.clone();
        let own = new.text.chars().count();
        new.replace_range(0..own, &of(count));
        !layout_text(fonts, &new).overset
    };
    // Twice as many until there are too many, then between.
    let (mut low, mut high) = (0, 64);
    while high < 65536 && fits(high) {
        (low, high) = (high, high * 2);
    }
    while high - low > 1 {
        let middle = (low + high) / 2;
        match fits(middle) {
            true => low = middle,
            false => high = middle,
        }
    }
    of(low).trim_end().to_owned()
}

/// (Old enough to be everybody's: Cicero for typesetters, and in Chinese Wang Bo.)
const PLACEHOLDER: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur.";

pub const ZH: &[(&str, &str)] = &[(
    PLACEHOLDER,
    "豫章故郡，洪都新府。星分翼轸，地接衡庐。襟三江而带五湖，控蛮荆而引瓯越。物华天宝，龙光射牛斗之墟；人杰地灵，徐孺下陈蕃之榻。雄州雾列，俊采星驰。落霞与孤鹜齐飞，秋水共长天一色。渔舟唱晚，响穷彭蠡之滨；雁阵惊寒，声断衡阳之浦。",
)];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;
    use bae_draw::{NewArt, NewKind};
    use bae_model::Value;

    fn text(source: TextDocument) -> NewArt {
        NewArt {
            kind: NewKind::Text {
                at: [100.0, 200.0],
                source: Box::new(source),
                along: None,
            },
            name: None,
            set: Default::default(),
            mask: None,
            effects: Vec::new(),
        }
    }

    /// Where each line of a text of the drawing is, in the drawing.
    fn lines(desk: &Desk, art: &PrimPath) -> Vec<[f64; 2]> {
        let text = text_of(&desk.stage, art).unwrap();
        let to = bae_draw::place::in_drawing(&desk.stage, art);
        let layout = with_fonts(|fonts| layout_text(fonts, &text)).unwrap();
        let lines = layout.lines.iter();
        let at = lines.map(|l| to * bae_vector::kurbo::Point::new(l.x, l.baseline));
        at.map(|p| [p.x, p.y]).collect()
    }

    #[test]
    fn a_text_loses_its_box_and_gets_one() {
        let mut source = crate::canvas::letters::first_style();
        source.text = "One two three four five six seven".into();
        (source.box_size, source.box_position) = (Some([60.0, 400.0]), Some([5.0, 7.0]));
        let mut desk = Desk::new(vec![text(source)]);
        let art = desk.objects[0].clone();
        let was = lines(&desk, &art);
        assert!(was.len() > 2);
        let near = |a: &[[f64; 2]], b: &[[f64; 2]]| {
            let far = a.iter().zip(b);
            let far = far.map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]));
            assert_eq!(a.len(), b.len(), "{a:?} {b:?}");
            assert!(far.fold(0.0, f64::max) < 0.05, "{a:?} {b:?}");
        };
        let turn = |desk: &mut Desk| {
            let art = art.clone();
            desk.go(|cx| convert(cx, &[art]));
        };
        turn(&mut desk);
        let now = text_of(&desk.stage, &art).unwrap();
        assert!(now.box_size.is_none() && now.text.contains('\u{3}'));
        near(&lines(&desk, &art), &was);
        turn(&mut desk);
        assert!(text_of(&desk.stage, &art).unwrap().box_size.is_some());
        near(&lines(&desk, &art), &was);
    }

    #[test]
    fn a_box_is_filled_and_has_options() {
        let mut source = crate::canvas::letters::first_style();
        source.text = "x".into();
        (source.box_size, source.box_position) = (Some([200.0, 100.0]), Some([0.0, 0.0]));
        let mut desk = Desk::new(vec![text(source)]);
        let art = desk.objects[0].clone();
        desk.go(|cx| fill(cx, std::slice::from_ref(&art)));
        let now = text_of(&desk.stage, &art).unwrap();
        assert!(now.text.chars().count() > 40, "{}", now.text);
        let layout = with_fonts(|fonts| layout_text(fonts, &now)).unwrap();
        assert!(!layout.overset);
        let values = json!({"width": 300.0, "height": 120.0, "inset": 4.0, "first_min": 0.0,
            "first_baseline": "cap_height", "horizontal": "center"});
        let run = runs(COMMANDS[0], values.as_object().unwrap(), &[art.clone()]).unwrap();
        desk.go(|cx| cx.invoke_with(&run.id, run.params.clone()));
        let view = desk.stage.prim(&art).unwrap();
        let Some(Value::TextDocument(now)) = view.value("text:source") else {
            panic!()
        };
        assert_eq!(now.box_size, Some([300.0, 120.0]));
        let own = &now.text_box;
        assert_eq!((own.inset, own.align), (4.0, BoxAlign::Center));
        assert_eq!(own.first_baseline, FirstBaseline::CapHeight);
    }

    #[test]
    fn a_headline_is_as_wide_as_its_box() {
        let mut source = crate::canvas::letters::first_style();
        source.text = "Title".into();
        (source.box_size, source.box_position) = (Some([200.0, 100.0]), Some([0.0, 0.0]));
        let mut desk = Desk::new(vec![text(source)]);
        let art = desk.objects[0].clone();
        desk.go(|cx| fit_headline(cx, std::slice::from_ref(&art)));
        let now = text_of(&desk.stage, &art).unwrap();
        let layout = with_fonts(|fonts| layout_text(fonts, &now)).unwrap();
        assert_eq!(layout.lines.len(), 1);
        assert!((layout.lines[0].width - 200.0).abs() < 1.0);
    }
}

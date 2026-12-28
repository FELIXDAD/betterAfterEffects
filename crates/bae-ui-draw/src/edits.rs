//! More of the Edit, Object and Type menus: the same transform again, colors of all that is
//! selected, artboards that fit, letters. Each does what Illustrator 30.4 did when it was asked by
//! a script with the same objects.

use bae_draw::commands::new_name;
use bae_draw::scene::{self, Painter};
use bae_draw::tones::{self, Along, Tone};
use bae_draw::{place, query};
use bae_model::{LineOrientation, PrimPath, PrimType, Stage, TextDocument, UNDO_GROUP, Value};
use bae_model::{TextReplacement, UndoGroup};
use bae_ui::PanelContext;
use bae_vector::kurbo::{Affine, Rect};
use serde_json::{Value as Json, json};

use crate::canvas::sources::CanvasSources;
use crate::objects::Item;
use crate::paint::{self, PRINT};
use crate::state::{self, DrawState};

const fn item(id: &'static str, needs: bool) -> Item {
    Item { id, needs }
}

pub const AGAIN: &str = "draw.transform_again";

pub const ITEMS: &[Item] = &[
    // Covers in part: `ai:menu/transformagain`: not what was done to single anchors, not compared in a window yet
    item(AGAIN, true),
    // Covers in part: `ai:menu/Selection Hat 2`: also when the layer is empty, there Illustrator did nothing
    item("draw.to_layer", true),
    // Covers in part: `ai:menu/ungroupAll`: not compared in a window yet
    item("draw.ungroup_all", true),
    // Covers in part: `ai:menu/Selection Hat 5`, `ai:menu/Selection Hat 7`: not compared in a window yet
    item("draw.lock_above", true),
    item("draw.lock_layers", true),
    // Covers in part: `ai:menu/Selection Hat 4`, `ai:menu/Selection Hat 6`: not compared in a window yet
    item("draw.hide_above", true),
    item("draw.hide_layers", true),
    // Covers in part: `ai:menu/Colors3`, `ai:menu/Colors4`, `ai:menu/Colors5`: no message where there is nothing to blend
    item("draw.blend_depth", true),
    item("draw.blend_across", true),
    item("draw.blend_down", true),
    // Covers in part: `ai:menu/Colors6`: of inks by our own profile
    item("draw.invert_colors", true),
    // Covers in part: `ai:menu/Colors7`: a gray is a color like the others
    item("draw.to_gray", true),
    // Covers in part: `ai:menu/Colors8`, `ai:menu/Colors9`: colors of the document's kind only, by our own profile; that of the other kind is grey
    item("draw.to_cmyk", true),
    item("draw.to_rgb", true),
    // Covers in part: `ai:menu/doc-color-cmyk`, `ai:menu/doc-color-rgb`: by our own profile; what an .ai file has that only shows is not converted
    item("draw.mode_cmyk", false),
    item("draw.mode_rgb", false),
    // Covers in part: `ai:menu/setCropMarks`: rectangles only
    item("draw.artboard_convert", true),
    // Covers in part: `ai:menu/Fit Artboard to artwork bounds`, `ai:menu/Fit Artboard to selected Art`: not compared in a window yet
    item("draw.artboard_fit_art", false),
    item("draw.artboard_fit_selection", true),
    // Covers in part: `ai:menu/Switch Orientation`: also without the artboard tool
    item("draw.artboard_turn", false),
    // Covers in part: `ai:menu/#1936292352`, `ai:menu/#1936292353`, `ai:menu/#1936292354`: no check mark at the one it is
    item("draw.size_6", false),
    item("draw.size_7", false),
    item("draw.size_8", false),
    // Covers in part: `ai:menu/#1936292355`, `ai:menu/#1936292356`, `ai:menu/#1936292357`: no check mark at the one it is
    item("draw.size_9", false),
    item("draw.size_10", false),
    item("draw.size_11", false),
    // Covers in part: `ai:menu/#1936292358`, `ai:menu/#1936292359`, `ai:menu/#1936292360`: no check mark at the one it is
    item("draw.size_12", false),
    item("draw.size_14", false),
    item("draw.size_18", false),
    // Covers in part: `ai:menu/#1936292361`, `ai:menu/#1936292362`, `ai:menu/#1936292363`: no check mark at the one it is
    item("draw.size_21", false),
    item("draw.size_24", false),
    item("draw.size_36", false),
    // Covers in part: `ai:menu/#1936292364`, `ai:menu/#1936292365`, `ai:menu/#1936292366`: no check mark at the one it is
    item("draw.size_48", false),
    item("draw.size_60", false),
    item("draw.size_72", false),
    // Covers in part: `ai:menu/UpperCase Change Case Item`, `ai:menu/LowerCase Change Case Item`: not compared in a window yet
    item("draw.case_upper", false),
    item("draw.case_lower", false),
    // Covers in part: `ai:menu/Title Case Change Case Item`, `ai:menu/Sentence case Change Case Item`: not compared in a window yet
    item("draw.case_title", false),
    item("draw.case_sentence", false),
    // Covers in part: `ai:menu/outline`: not of text along a path, not of one that clips or has a mask
    item("draw.create_outlines", true),
    // Covers in part: `ai:menu/type-horizontal`, `ai:menu/type-vertical`: not while a text is typed
    item("draw.text_horizontal", true),
    item("draw.text_vertical", true),
    // Covers in part: `ai:menu/~bullet`, `ai:menu/~copyright`, `ai:menu/~ellipsis`: their keys do nothing while a text is typed
    item("draw.char_bullet", false),
    item("draw.char_copyright", false),
    item("draw.char_ellipsis", false),
    // Covers in part: `ai:menu/~paragraphSymbol`, `ai:menu/~registeredTrademark`: their keys do nothing while a text is typed
    item("draw.char_paragraph", false),
    item("draw.char_registered", false),
    // Covers in part: `ai:menu/~sectionSymbol`, `ai:menu/~trademarkSymbol`: their keys do nothing while a text is typed
    item("draw.char_section", false),
    item("draw.char_trademark", false),
    // Covers in part: `ai:menu/~emDash`, `ai:menu/~enDash`, `ai:menu/~discretionaryHyphen`: their keys do nothing while a text is typed
    item("draw.char_em_dash", false),
    item("draw.char_en_dash", false),
    item("draw.char_soft_hyphen", false),
    // Covers in part: `ai:menu/~doubleLeftQuote`, `ai:menu/~doubleRightQuote`: their keys do nothing while a text is typed
    item("draw.char_quote_1", false),
    item("draw.char_quote_2", false),
    // Covers in part: `ai:menu/~singleLeftQuote`, `ai:menu/~singleRightQuote`: their keys do nothing while a text is typed
    item("draw.char_quote_3", false),
    item("draw.char_quote_4", false),
    // Covers in part: `ai:menu/~emSpace`, `ai:menu/~enSpace`, `ai:menu/#472`: not compared in a window yet
    item("draw.char_em_space", false),
    item("draw.char_en_space", false),
    item("draw.char_no_break", false),
    // Covers in part: `ai:menu/~hairSpace`, `ai:menu/~thinSpace`, `ai:menu/~forcedLineBreak`: not compared in a window yet
    item("draw.char_hair_space", false),
    item("draw.char_thin_space", false),
    item("draw.char_line_break", false),
    item("draw.convert_type", true),
    item("draw.placeholder", true),
    // Covers in part: `ai:menu/fitHeadline`: by tracking alone, not compared with Illustrator in a window yet
    item("draw.fit_headline", true),
];

/// The character a line of Type ▸ Insert puts where the caret is.
pub fn character(id: &str) -> Option<char> {
    Some(match id.strip_prefix("draw.char_")? {
        "bullet" => '•',
        "copyright" => '©',
        "ellipsis" => '…',
        "paragraph" => '¶',
        "registered" => '®',
        "section" => '§',
        "trademark" => '™',
        "em_dash" => '—',
        "en_dash" => '–',
        "soft_hyphen" => '\u{ad}',
        "quote_1" => '“',
        "quote_2" => '”',
        "quote_3" => '‘',
        "quote_4" => '’',
        "em_space" => '\u{2003}',
        "en_space" => '\u{2002}',
        "no_break" => '\u{a0}',
        "hair_space" => '\u{200a}',
        "thin_space" => '\u{2009}',
        // (A soft return, as in the text engine's own data.)
        "line_break" => '\u{3}',
        _ => return None,
    })
}

/// `text` as Type ▸ Change Case writes it, letter by letter. A word goes on after `_`, `:`, `.` and
/// an apostrophe; a sentence begins after `!` and `?`, and after a period it is left as it is (30.4
/// does it so).
fn cased(text: &str, how: &str) -> Vec<(char, String)> {
    let mut before: Option<char> = None;
    let mut begins = true;
    // The last one that is no space.
    let mut mark: Option<char> = None;
    let word_goes_on = |c: char| c.is_alphanumeric() || matches!(c, '_' | ':' | '.' | '\'' | '’');
    text.chars()
        .map(|c| {
            let first = match how {
                "title" => !before.is_some_and(word_goes_on),
                "sentence" => begins,
                _ => how == "upper",
            };
            let after_period = before.is_some_and(char::is_whitespace) && mark == Some('.');
            let stays = how == "sentence" && !begins && after_period;
            before = Some(c);
            if !c.is_whitespace() {
                mark = Some(c);
            }
            if c.is_alphanumeric() {
                begins = false;
            } else if matches!(c, '!' | '?' | '\n' | '\r') {
                begins = true;
            }
            let now = match first {
                _ if stays => c.to_string(),
                true => c.to_uppercase().collect(),
                false => c.to_lowercase().collect(),
            };
            (c, now)
        })
        .collect()
}

/// What of `text` becomes something else then, from the end on: what is before it stays where it is.
fn replacements(text: &TextDocument, how: &str) -> (String, Vec<TextReplacement>) {
    let all = cased(&text.text, how);
    let mut edits: Vec<TextReplacement> = Vec::new();
    for (i, (was, now)) in all.iter().enumerate() {
        if now.chars().eq([*was]) {
            continue;
        }
        // (A letter that has other styles than the one before is one by itself.)
        let new_style = text.runs.iter().any(|run| run.start == i);
        match edits.last_mut().filter(|e| e.range.end == i && !new_style) {
            Some(last) => {
                last.range.end += 1;
                last.text.push_str(now);
            }
            None => edits.push(TextReplacement {
                range: i..i + 1,
                text: now.clone(),
            }),
        }
    }
    edits.reverse();
    (all.into_iter().map(|(_, now)| now).collect(), edits)
}

/// Of a color what Edit Colors ▸ Convert to Grayscale makes of it: so light as it looks, in black.
fn gray(tone: &Tone, cmyk: bool) -> Tone {
    const PART: [f64; 3] = [0.3, 0.59, 0.11];
    let sum = |of: &[f64]| -> f64 { of.iter().zip(PART).map(|(v, part)| v * part).sum() };
    let black = match tone.ink {
        Some(ink) => (sum(&ink[..3]) + ink[3]).min(1.0),
        None => 1.0 - sum(&tone.color),
    };
    let ink = [0.0, 0.0, 0.0, black];
    match cmyk {
        true => Tone {
            color: (PRINT.rgb)(ink),
            ink: Some(ink),
        },
        false => Tone {
            color: [1.0 - black; 3],
            ink: None,
        },
    }
}

/// The opposite of a color. (Black alone stays, as in Illustrator; other inks go by their light.)
fn inverted(tone: &Tone) -> Tone {
    match tone.ink {
        Some([0.0, 0.0, 0.0, _]) => *tone,
        Some(_) => {
            let ink = (PRINT.inks)(tone.color.map(|v| 1.0 - v));
            Tone {
                color: (PRINT.rgb)(ink),
                ink: Some(ink),
            }
        }
        None => Tone {
            color: tone.color.map(|v| 1.0 - v),
            ink: None,
        },
    }
}

/// `art.edit_colors`'s parameters for `how`: every color in `objects` and what it becomes.
fn recolor(stage: &Stage, objects: &[PrimPath], how: impl Fn(&Tone) -> Tone, all: bool) -> Json {
    let found = tones::of(stage, objects);
    let colors: Vec<_> = found.colors.iter().map(|tone| (tone, how(tone))).collect();
    // (A spot color is what it is, but for a gray one.)
    let swatches = found.swatches.iter().filter(|_| all).filter_map(|path| {
        let (color, ink, _) = bae_draw::swatches::shown(stage, path)?;
        let tone = Tone::of(color.as_ref(), ink.as_ref());
        Some((path, how(&tone)))
    });
    let swatches: Vec<_> = swatches.collect();
    json!({"objects": objects, "colors": colors, "swatches": swatches})
}

/// What an object covers in the drawing, with its strokes and letters.
pub fn extent(painter: &Painter<'_>, stage: &Stage, art: &PrimPath) -> Option<Rect> {
    let within = art.parent().map(|p| place::in_drawing(stage, &p));
    scene::bounds(&painter.art(art, within.unwrap_or(Affine::IDENTITY)))
}

fn on(stage: &Stage, path: &PrimPath, attr: &str) -> Option<bool> {
    match stage.prim(path)?.value(attr) {
        Some(Value::Bool(on)) => Some(*on),
        _ => None,
    }
}

/// Of layers and objects from the top down those above the lowest of `chosen` that lie over one of
/// them; not what is hidden or locked. A group is one.
fn above(
    stage: &Stage,
    painter: &Painter<'_>,
    layers: &[PrimPath],
    chosen: &[PrimPath],
) -> Vec<PrimPath> {
    let mut open: Vec<PrimPath> = layers.iter().rev().cloned().collect();
    let mut seen: Vec<(PrimPath, Option<Rect>)> = Vec::new();
    let mut out = Vec::new();
    while let Some(path) = open.pop() {
        if on(stage, &path, "locked") == Some(true) || on(stage, &path, "visible") == Some(false) {
            continue;
        }
        if chosen.contains(&path) {
            let area = extent(painter, stage, &path);
            let over = |(_, of): &(PrimPath, Option<Rect>)| {
                let both = of.zip(area).map(|(a, b)| a.intersect(b));
                both.is_some_and(|r| r.width() > 0.0 && r.height() > 0.0)
            };
            let (over, rest): (Vec<_>, Vec<_>) = seen.into_iter().partition(over);
            out.extend(over.into_iter().map(|(path, _)| path));
            seen = rest;
        } else if stage
            .prim(&path)
            .is_some_and(|v| v.is_a(&PrimType::ART_LAYER))
            || chosen.iter().any(|c| path.is_prefix_of(c))
        {
            open.extend(query::artwork(stage, &path).into_iter().rev());
        } else {
            let area = extent(painter, stage, &path);
            seen.push((path, area));
        }
    }
    out
}

/// The layers, and those in them, that have nothing of `chosen` in them. (Not those in a layer that
/// something is selected in directly.)
fn other_layers(stage: &Stage, layers: &[PrimPath], chosen: &[PrimPath]) -> Vec<PrimPath> {
    let mut open = layers.to_vec();
    let mut out = Vec::new();
    while let Some(layer) = open.pop() {
        if !chosen.iter().any(|c| layer.is_prefix_of(c)) {
            out.push(layer);
        } else if !chosen.iter().any(|c| c.parent().as_ref() == Some(&layer)) {
            let inside = query::artwork(stage, &layer).into_iter();
            open.extend(inside.filter(|p| {
                let view = stage.prim(p);
                view.is_some_and(|v| v.is_a(&PrimType::ART_LAYER))
            }));
        }
    }
    out
}

/// Runs `all` as one step.
pub fn as_one(cx: &mut PanelContext<'_>, all: Vec<(&str, Json)>) {
    let group = UndoGroup::new();
    let several = all.len() > 1;
    for (command, mut params) in all {
        if several {
            params[UNDO_GROUP] = json!(group);
        }
        cx.invoke_with(command, params);
    }
}

/// Whether there is something that can be done again.
pub fn can_again(state: &DrawState) -> bool {
    state.transformed.is_some()
}

/// `false`: it is none of [`ITEMS`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if !ITEMS.iter().any(|i| i.id == id) {
        return false;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let stage = cx.stage;
    if let Some(letter) = character(id) {
        if state.typed.is_some() {
            state.inserted.push(letter);
        }
        return true;
    }
    let size = id.strip_prefix("draw.size_").and_then(|s| s.parse().ok());
    if let Some(size) = size {
        let size: f64 = size;
        crate::type_panels::restyle(cx, &mut state, json!({"font_size": size}), false);
        return true;
    }
    if let Some(how) = id.strip_prefix("draw.case_") {
        change_case(cx, &mut state, how);
        return true;
    }
    let Some(drawing) = state.drawing(stage) else {
        return true;
    };
    let selection = state.selection(stage);
    let cmyk = query::drawing_info(stage, &drawing).is_some_and(|info| info.cmyk);
    let project = cx.resources.get::<bae_ui::files::ProjectFile>();
    let project = project.cloned().unwrap_or_default();
    let sources = CanvasSources::new(project);
    let painter = Painter::new(stage, &drawing, &sources);
    let layers = query::layers(stage, &drawing);
    let objects = json!(selection);
    match id {
        "draw.artboard_fit_art" => {
            let art = layers.iter().filter_map(|l| extent(&painter, stage, l));
            fit(cx, &mut state, art.reduce(|a, b| a.union(b)));
        }
        "draw.artboard_turn" => {
            let board = state.board(stage);
            let board = board.and_then(|b| query::artboard_info(stage, &b));
            if let Some(board) = board {
                let ([x, y], [w, h]) = (board.origin, board.size);
                // (About its middle.)
                let origin = [x + (w - h) / 2.0, y + (h - w) / 2.0];
                let params = json!({"artboard": board.path, "size": [h, w], "origin": origin,
                    "with_artwork": false});
                cx.invoke_with("artboard.update", params);
            }
        }
        _ if selection.is_empty() => {}
        "draw.artboard_fit_selection" => {
            let art = selection.iter().filter_map(|o| extent(&painter, stage, o));
            fit(cx, &mut state, art.reduce(|a, b| a.union(b)));
        }
        "draw.artboard_convert" => crate::artboards::convert(cx, &mut state),
        AGAIN => {
            let Some(mut does) = state.transformed.clone() else {
                return true;
            };
            does["objects"] = objects;
            if does.get("copy") == Some(&json!(true)) {
                let names: Vec<String> = selection.iter().map(|_| new_name("art")).collect();
                does["prims"] = json!(names);
                state.select_after(stage, names);
            }
            cx.invoke_with("art.transform", does);
        }
        "draw.to_layer" => {
            let Some(layer) = state.layer(stage) else {
                return true;
            };
            // (Below what is there, and what is in it already stays.)
            let mut go = selection;
            go.retain(|o| o.parent().as_ref() != Some(&layer));
            let last = query::artwork(stage, &layer).pop();
            let to = match last {
                Some(last) => json!({"below": last}),
                None => json!({"into": layer}),
            };
            if !go.is_empty() {
                cx.invoke_with("art.reorder", json!({"objects": go, "to": to}));
            }
        }
        "draw.ungroup_all" => {
            let mut groups = selection.clone();
            groups.retain(|g| crate::objects::is_group(stage, g));
            if groups.is_empty() {
                return true;
            }
            let mut names = Vec::new();
            for object in &selection {
                left_of(stage, object, true, &mut names);
            }
            state.select_after(stage, names);
            cx.invoke_with("art.ungroup", json!({"groups": groups, "all": true}));
        }
        "draw.lock_above" | "draw.hide_above" | "draw.lock_layers" | "draw.hide_layers" => {
            let found = match id.ends_with("above") {
                true => above(stage, &painter, &layers, &selection),
                false => other_layers(stage, &layers, &selection),
            };
            let (attr, value) = match id.starts_with("draw.lock") {
                true => ("locked", true),
                false => ("visible", false),
            };
            if !found.is_empty() {
                cx.invoke_with("art.update", json!({"objects": found, attr: value}));
            }
        }
        "draw.blend_depth" | "draw.blend_across" | "draw.blend_down" => {
            let along = match id {
                "draw.blend_across" => Along::Across,
                "draw.blend_down" => Along::Down,
                _ => Along::Depth,
            };
            let all = tones::blended(stage, &selection, along);
            let one = |(path, tone): (PrimPath, Tone)| {
                let color = bae_ui_panels::colors::Mixed {
                    rgb: tone.color,
                    ink: tone.ink,
                };
                let set = paint::values(printed(color, cmyk), cmyk).into_iter();
                let set = set.map(|(what, v)| (format!("fill:{what}"), v));
                let set: std::collections::BTreeMap<_, _> = set.collect();
                ("art.set_look", json!({"objects": [path], "set": set}))
            };
            as_one(cx, all.into_iter().map(one).collect());
        }
        "draw.invert_colors" => {
            cx.invoke_with(
                "art.edit_colors",
                recolor(stage, &selection, inverted, false),
            );
        }
        "draw.to_gray" => {
            let params = recolor(stage, &selection, |tone| gray(tone, cmyk), true);
            cx.invoke_with("art.edit_colors", params);
        }
        "draw.to_cmyk" | "draw.to_rgb" => {
            let mode = id.trim_start_matches("draw.to_");
            if (mode == "cmyk") == cmyk {
                let params = json!({"drawing": drawing, "mode": mode, "objects": selection});
                cx.invoke_with("drawing.set_color_mode", params);
            }
        }
        "draw.mode_cmyk" | "draw.mode_rgb" => {
            let mode = id.trim_start_matches("draw.mode_");
            if (mode == "cmyk") != cmyk {
                let params = json!({"drawing": drawing, "mode": mode});
                cx.invoke_with("drawing.set_color_mode", params);
            }
        }
        "draw.create_outlines" => {
            let mut texts = Vec::new();
            for art in &selection {
                crate::type_panels::texts(stage, art, &mut texts);
            }
            texts.retain(|text| can_outline(stage, text));
            if !texts.is_empty() {
                state.select_new_after(stage);
                cx.invoke_with("art.create_outlines", json!({ "objects": texts }));
            }
        }
        "draw.convert_type" => crate::texts::convert(cx, &selection),
        "draw.placeholder" => crate::texts::fill(cx, &selection),
        "draw.fit_headline" => crate::texts::fit_headline(cx, &selection),
        "draw.text_horizontal" | "draw.text_vertical" => {
            let to = match id {
                "draw.text_vertical" => LineOrientation::Vertical,
                _ => LineOrientation::Horizontal,
            };
            let mut texts = Vec::new();
            for art in &selection {
                crate::type_panels::texts(stage, art, &mut texts);
            }
            let turned = texts.into_iter().filter_map(|art| {
                let mut doc = text_of(stage, &art).filter(|t| t.line_orientation != to)?;
                doc.line_orientation = to;
                Some(("art.set_text", json!({"art": art, "source": doc})))
            });
            as_one(cx, turned.collect());
        }
        _ => {}
    }
    true
}

/// A color of a document of inks looks as they do.
fn printed(color: bae_ui_panels::colors::Mixed, cmyk: bool) -> bae_ui_panels::colors::Mixed {
    match color.ink.filter(|_| cmyk) {
        Some(ink) => bae_ui_panels::colors::Mixed {
            rgb: (PRINT.rgb)(ink),
            ink: Some(ink),
        },
        None => color,
    }
}

pub fn text_of(stage: &Stage, art: &PrimPath) -> Option<TextDocument> {
    match stage.prim(art)?.value("text:source")? {
        Value::TextDocument(text) => Some((**text).clone()),
        _ => None,
    }
}

fn can_outline(stage: &Stage, text: &PrimPath) -> bool {
    let along = stage.prim(text).is_some_and(|v| {
        let kind = v.value("text:kind").and_then(Value::as_str);
        kind == Some("path") || v.value("clips") == Some(&Value::Bool(true))
    });
    let empty = text_of(stage, text).is_none_or(|t| t.text.trim().is_empty());
    !along
        && !empty
        && query::mask(stage, text).is_none()
        && !bae_draw::pick::is_locked(stage, text)
}

/// The names of what is left when all groups in `object` are gone.
fn left_of(stage: &Stage, object: &PrimPath, first: bool, out: &mut Vec<String>) {
    let whole =
        !crate::objects::is_group(stage, object) || !first && crate::objects::clips(stage, object);
    if whole {
        return out.push(object.name().to_owned());
    }
    for inside in query::artwork(stage, object) {
        left_of(stage, &inside, false, out);
    }
}

/// The active artboard becomes `area`.
fn fit(cx: &mut PanelContext<'_>, state: &mut DrawState, area: Option<Rect>) {
    let board = state.board(cx.stage);
    if let (Some(area), Some(board)) = (area, board) {
        // (An artboard is a point wide at least.)
        let size = [area.width().max(1.0), area.height().max(1.0)];
        let params = json!({"artboard": board, "origin": [area.x0, area.y0], "size": size,
            "with_artwork": false});
        cx.invoke_with("artboard.update", params);
    }
}

fn change_case(cx: &mut PanelContext<'_>, state: &mut DrawState, how: &str) {
    if let Some(typed) = &state.typed {
        // What is selected of it is typed again.
        let Some(range) = typed.range.clone().filter(|r| !r.is_empty()) else {
            return;
        };
        let part: String = typed
            .doc
            .text
            .chars()
            .skip(range.start)
            .take(range.len())
            .collect();
        let now = cased(&part, how)
            .into_iter()
            .flat_map(|(_, now)| now.chars().collect::<Vec<_>>());
        state.inserted.extend(now.collect::<Vec<_>>());
        return;
    }
    let mut texts = Vec::new();
    for art in &state.selection(cx.stage) {
        crate::type_panels::texts(cx.stage, art, &mut texts);
    }
    let all = texts.into_iter().filter_map(|art| {
        let doc = text_of(cx.stage, &art)?;
        let (text, edits) = replacements(&doc, how);
        (!edits.is_empty()).then(|| {
            (
                "art.set_text",
                json!({"art": art, "text": text, "edits": edits}),
            )
        })
    });
    let all = all.collect();
    as_one(cx, all);
}

/// The titles of the commands: what a step to undo is called.
pub const ZH: &[(&str, &str)] = &[
    ("Edit Colors", "编辑颜色"),
    ("Split Into Grid", "分割为网格"),
    ("Clean Up", "清理"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use bae_draw::{NewArt, NewKind};
    use bae_model::Value as V;

    fn color([r, g, b]: [f64; 3]) -> V {
        V::Color([r / 255.0, g / 255.0, b / 255.0, 1.0])
    }

    fn filled(area: [f64; 4], rgb: [f64; 3]) -> NewArt {
        let kind = V::Enum("color".into());
        rectangle(area, &[("fill:kind", kind), ("fill:color", color(rgb))])
    }

    fn fill(desk: &Desk, i: usize) -> [f64; 3] {
        let view = desk.stage.prim(&desk.objects[i]).unwrap();
        match view.value("fill:color") {
            Some(V::Color([r, g, b, _])) => [*r, *g, *b].map(|v| (v * 255.0).round()),
            other => panic!("{other:?}"),
        }
    }

    fn choose(desk: &Desk, of: &[usize]) {
        let all = of.iter().map(|i| desk.objects[*i].clone()).collect();
        desk.state.lock().select(all);
    }

    fn corner(desk: &Desk, path: &PrimPath) -> [f64; 2] {
        let area = place::bounds(&desk.stage, path, Affine::IDENTITY).unwrap();
        [area.x0, area.y0].map(f64::round)
    }

    /// The fills Illustrator 30.4 gave these objects (their places and colors are the same).
    #[test]
    fn colors_blend_as_in_illustrator() {
        const FILLS: [[f64; 3]; 8] = [
            [255.0, 0.0, 0.0],
            [247.0, 14.0, 7.0],
            [239.0, 29.0, 14.0],
            [231.0, 43.0, 21.0],
            [224.0, 57.0, 29.0],
            [216.0, 71.0, 36.0],
            [208.0, 86.0, 43.0],
            [200.0, 100.0, 50.0],
        ];
        // From the top down; the one without a fill does not count.
        let places = [
            [550.0, 350.0, 40.0, 40.0],
            [500.0, 0.0, 20.0, 20.0],
            [460.0, 100.0, 20.0, 20.0],
            [420.0, 100.0, 20.0, 20.0],
            [380.0, 100.0, 20.0, 20.0],
            [80.0, 220.0, 20.0, 90.0],
            [200.0, 100.0, 60.0, 20.0],
            [10.0, 300.0, 20.0, 20.0],
        ];
        let first = [
            [255.0, 0.0, 0.0],
            [10.0, 200.0, 30.0],
            [153.0; 3],
            [108.0, 222.0, 120.0],
            [0.0; 3],
            [120.0; 3],
            [0.0, 0.0, 255.0],
            [200.0, 100.0, 50.0],
        ];
        let mut art: Vec<_> = places
            .iter()
            .zip(first)
            .map(|(p, c)| filled(*p, c))
            .collect();
        art.push(rectangle([300.0, 0.0, 20.0, 20.0], &[]));
        let mut desk = Desk::new(art);
        let all: Vec<usize> = (0..9).collect();
        choose(&desk, &all);
        desk.go(|cx| act("draw.blend_depth", cx));
        for (i, is) in FILLS.iter().enumerate() {
            assert_eq!(fill(&desk, i), *is, "{i}");
        }
        desk.undo();
        // From the left to the right the last two of them are the other way round.
        desk.go(|cx| act("draw.blend_across", cx));
        assert_eq!([fill(&desk, 5), fill(&desk, 6)], [FILLS[6], FILLS[5]]);
        desk.undo();
        assert_eq!(fill(&desk, 5), [120.0; 3]);
        // Two are not enough.
        choose(&desk, &[0, 7, 8]);
        desk.go(|cx| act("draw.blend_down", cx));
        assert_eq!(fill(&desk, 0), first[0]);
    }

    #[test]
    fn colors_are_turned_round_and_gray_as_in_illustrator() {
        let tone = |rgb: [f64; 3], ink: Option<[f64; 4]>| Tone {
            color: rgb.map(|v| v / 255.0),
            ink: ink.map(|ink| ink.map(|v| v / 100.0)),
        };
        // What it said of the gray of each: how much black.
        let light = [
            ([255.0, 0.0, 0.0], 70.0),
            ([10.0, 200.0, 30.0], 51.256),
            ([120.0, 120.0, 120.0], 52.943),
            ([0.0, 0.0, 255.0], 89.0),
            ([200.0, 100.0, 50.0], 51.176),
        ];
        for (rgb, black) in light {
            let is = gray(&tone(rgb, None), false);
            assert!(((1.0 - is.color[0]) * 100.0 - black).abs() < 0.01, "{is:?}");
        }
        let inks = [
            ([0.0, 100.0, 100.0, 0.0], 70.0),
            ([80.0, 0.0, 90.0, 10.0], 43.9),
            ([0.0, 0.0, 0.0, 50.0], 50.0),
            ([100.0, 90.0, 0.0, 0.0], 83.1),
            ([20.0, 60.0, 80.0, 5.0], 55.2),
        ];
        for (ink, black) in inks {
            let is = gray(&tone([0.0; 3], Some(ink)), true).ink.unwrap();
            assert!((is[3] * 100.0 - black).abs() < 0.01, "{is:?}");
            assert_eq!(is[..3], [0.0; 3]);
        }
        let is = inverted(&tone([10.0, 200.0, 30.0], None)).color;
        assert_eq!(is.map(|v| (v * 255.0).round()), [245.0, 55.0, 225.0]);
        let black = tone([127.0; 3], Some([0.0, 0.0, 0.0, 50.0]));
        assert_eq!(inverted(&black), black);

        let area = [0.0, 0.0, 10.0, 10.0];
        let mut desk = Desk::new(vec![filled(area, [255.0, 0.0, 0.0])]);
        choose(&desk, &[0]);
        desk.go(|cx| act("draw.invert_colors", cx));
        assert_eq!(fill(&desk, 0), [0.0, 255.0, 255.0]);
        desk.go(|cx| act("draw.to_gray", cx));
        assert_eq!(fill(&desk, 0), [179.0; 3]);
        desk.undo();
        desk.undo();
        assert_eq!(fill(&desk, 0), [255.0, 0.0, 0.0]);
    }

    /// Everything that Illustrator 30.4 was given and made of it.
    #[test]
    fn letters_change_their_case_as_in_illustrator() {
        let now = |how: &str, text: &str| -> String {
            cased(text, how).into_iter().map(|(_, now)| now).collect()
        };
        for (was, is) in [
            ("one. two. three", "One. two. three"),
            (
                "wait... what? \"yes\" (no) “ok”",
                "Wait... what? \"Yes\" (no) “ok”",
            ),
            ("a. b.c d.e. fgh. i", "A. b.c d.e. fgh. i"),
            (
                "it ends. New ONE. next\u{3}line\npara (x). y",
                "It ends. New one. next\u{3}line\nPara (x). y",
            ),
            ("été! école", "Été! École"),
            ("one.two!three?four", "One.two!Three?Four"),
            ("(one) two", "(One) two"),
        ] {
            assert_eq!(now("sentence", was), is);
        }
        let was = "(one) \"two\" three/four five_six seven—eight nine:ten el.even o'clock \
                   d’accord 4you &x wORLD of-hand";
        let is = "(One) \"Two\" Three/Four Five_six Seven—Eight Nine:ten El.even O'clock \
                  D’accord 4you &X World Of-Hand";
        assert_eq!(now("title", was), is);
        assert_eq!(now("title", "été straße"), "Été Straße");
        assert_eq!(now("upper", "straße é"), "STRASSE É");
        // Only what is another letter is typed again.
        let mut doc = TextDocument::new("ab Cd ß", "ArialMT", 12.0);
        doc.style.fill_color = [0.0, 0.0, 0.0, 1.0];
        let (text, edits) = replacements(&doc, "upper");
        assert_eq!(text, "AB CD SS");
        assert_eq!(doc.retyped(&text, &edits).text, text);
        assert_eq!(edits.len(), 3);
    }

    #[test]
    fn a_transform_is_done_again_with_its_copy() {
        let black = [0.0; 3];
        let mut desk = Desk::new(vec![
            filled([0.0, 0.0, 10.0, 10.0], black),
            filled([100.0, 0.0, 10.0, 10.0], black),
        ]);
        choose(&desk, &[0]);
        desk.go(|cx| act(AGAIN, cx));
        assert_eq!(corner(&desk, &desk.objects[0]), [0.0, 0.0]);
        desk.state
            .lock()
            .did(&json!({"objects": ["x"], "move": [20.0, 5.0]}));
        desk.go(|cx| act(AGAIN, cx));
        desk.go(|cx| act(AGAIN, cx));
        assert_eq!(corner(&desk, &desk.objects[0]), [40.0, 10.0]);
        // Of another one, and with copies: the new one is selected and goes on.
        choose(&desk, &[1]);
        let copies = json!({"objects": ["x"], "prims": ["y"], "move": [20.0, 0.0], "copy": true});
        desk.state.lock().did(&copies);
        desk.go(|cx| act(AGAIN, cx));
        desk.go(|cx| act(AGAIN, cx));
        let last = desk.state.lock().selection(&desk.stage);
        assert_eq!(last.len(), 1);
        assert_eq!(corner(&desk, &last[0]), [140.0, 0.0]);
        assert_eq!(corner(&desk, &desk.objects[1]), [100.0, 0.0]);
        desk.undo();
        assert!(!desk.stage.has_prim(&last[0]));
    }

    #[test]
    fn what_lies_over_it_is_locked_and_other_layers_are_hidden() {
        let black = [0.0; 3];
        // over, far, x, under
        let mut desk = Desk::new(vec![
            filled([120.0, 120.0, 50.0, 50.0], black),
            filled([400.0, 120.0, 50.0, 50.0], black),
            filled([110.0, 110.0, 50.0, 50.0], black),
            filled([100.0, 100.0, 50.0, 50.0], black),
        ]);
        choose(&desk, &[2]);
        desk.go(|cx| act("draw.lock_above", cx));
        let is = |desk: &Desk, attr: &str| -> Vec<Option<bool>> {
            let all = desk.objects.iter();
            all.map(|o| on(&desk.stage, o, attr)).collect()
        };
        assert_eq!(is(&desk, "locked"), [Some(true), None, None, None]);
        desk.undo();
        desk.go(|cx| act("draw.hide_above", cx));
        assert_eq!(is(&desk, "visible"), [Some(false), None, None, None]);
        desk.undo();
        // Another layer above, one in that, and one beside it.
        let drawing = desk.drawing.clone();
        let layer = desk.objects[0].parent().unwrap();
        let new = |desk: &mut Desk, within: &PrimPath, name: &str| {
            let params = json!({"within": within, "name": name});
            desk.go(|cx| cx.invoke_with("art.create_layer", params));
        };
        new(&mut desk, &drawing, "two");
        let layers = query::layers(&desk.stage, &drawing);
        let two = layers.iter().find(|l| **l != layer).unwrap().clone();
        new(&mut desk, &two, "sub");
        new(&mut desk, &two, "beside");
        let of = |desk: &Desk, name: &str| {
            let all = query::artwork(&desk.stage, &two).into_iter();
            let is = |l: &PrimPath| {
                let view = desk.stage.prim(l).unwrap();
                view.value("name").and_then(V::as_str) == Some(name)
            };
            all.into_iter().find(is).unwrap()
        };
        let (sub, beside) = (of(&desk, "sub"), of(&desk, "beside"));
        let into = json!({"objects": [desk.objects[2]], "to": {"into": sub}});
        desk.go(|cx| cx.invoke_with("art.reorder", into));
        let moved = query::artwork(&desk.stage, &sub);
        desk.state.lock().select(moved.clone());
        desk.go(|cx| act("draw.hide_layers", cx));
        let seen = [&two, &sub, &beside, &layer].map(|l| on(&desk.stage, l, "visible"));
        assert_eq!(seen, [None, None, Some(false), Some(false)]);
        desk.undo();
        // Down to the layer that is chosen, under what is there.
        desk.state.lock().choose_layer(layer.clone());
        desk.go(|cx| act("draw.to_layer", cx));
        let names: Vec<_> = query::artwork(&desk.stage, &layer);
        assert_eq!(names.last().unwrap().name(), moved[0].name());
        assert_eq!(names.len(), 4);
    }

    #[test]
    fn artboards_fit_turn_and_are_made_of_rectangles() {
        let black = [0.0; 3];
        let mut lined = filled([100.0, 100.0, 50.0, 50.0], black);
        lined
            .set
            .insert("stroke:kind".into(), V::Enum("color".into()));
        lined.set.insert("stroke:width".into(), V::Float(10.0));
        let mut desk = Desk::new(vec![
            lined,
            filled([200.0, 200.0, 20.0, 20.0], black),
            filled([700.0, 100.0, 50.0, 80.0], black),
        ]);
        let boards = |desk: &Desk| -> Vec<([f64; 2], [f64; 2])> {
            let all = query::artboards(&desk.stage, &desk.drawing).into_iter();
            let all = all.filter_map(|b| query::artboard_info(&desk.stage, &b));
            all.map(|b| (b.origin, b.size)).collect()
        };
        choose(&desk, &[0, 1]);
        // (Strokes count.)
        desk.go(|cx| act("draw.artboard_fit_selection", cx));
        assert_eq!(boards(&desk), [([95.0, 95.0], [125.0, 125.0])]);
        desk.go(|cx| act("draw.artboard_fit_art", cx));
        assert_eq!(boards(&desk), [([95.0, 95.0], [655.0, 125.0])]);
        desk.undo();
        desk.undo();
        let board = query::artboards(&desk.stage, &desk.drawing)[0].clone();
        let size = json!({"artboard": board, "size": [600.0, 400.0], "with_artwork": false});
        desk.go(|cx| cx.invoke_with("artboard.update", size));
        desk.go(|cx| act("draw.artboard_turn", cx));
        assert_eq!(boards(&desk), [([100.0, -100.0], [400.0, 600.0])]);
        choose(&desk, &[2]);
        desk.go(|cx| act("draw.artboard_convert", cx));
        assert_eq!(boards(&desk)[1], ([700.0, 100.0], [50.0, 80.0]));
        assert!(!desk.stage.has_prim(&desk.objects[2]));
        let active = desk.state.lock().board(&desk.stage);
        let all = query::artboards(&desk.stage, &desk.drawing);
        assert_eq!(active.as_ref(), Some(&all[1]));
        desk.undo();
        assert!(desk.stage.has_prim(&desk.objects[2]));
        assert_eq!(boards(&desk).len(), 1);
    }

    /// Texts: sizes, case, orientation and outlines, each one step.
    #[test]
    fn the_type_menu_changes_texts() {
        let text = |at: [f64; 2], what: &str| NewArt {
            kind: NewKind::Text {
                at,
                source: Box::new(TextDocument::new(what, "ArialMT", 12.0)),
                along: None,
            },
            name: None,
            set: Default::default(),
            mask: None,
            effects: Vec::new(),
        };
        let black = [0.0; 3];
        let mut desk = Desk::new(vec![
            text([10.0, 50.0], "one two"),
            text([10.0, 90.0], "THREE"),
            filled([0.0, 0.0, 10.0, 10.0], black),
        ]);
        choose(&desk, &[0, 1, 2]);
        let all = |desk: &Desk| {
            [0, 1].map(|i| {
                let doc = text_of(&desk.stage, &desk.objects[i]).unwrap();
                let up = doc.line_orientation == LineOrientation::Vertical;
                (doc.text.clone(), doc.style.font_size, up)
            })
        };
        desk.go(|cx| act("draw.size_36", cx));
        desk.go(|cx| act("draw.case_title", cx));
        desk.go(|cx| act("draw.text_vertical", cx));
        let is = [
            ("One Two".to_owned(), 36.0, true),
            ("Three".into(), 36.0, true),
        ];
        assert_eq!(all(&desk), is);
        desk.undo();
        desk.undo();
        let is = [
            ("one two".to_owned(), 36.0, false),
            ("THREE".into(), 36.0, false),
        ];
        assert_eq!(all(&desk), is);
        desk.go(|cx| act("draw.create_outlines", cx));
        let chosen = desk.state.lock().selection(&desk.stage);
        assert_eq!(chosen.len(), 3);
        assert!(!desk.stage.has_prim(&desk.objects[0]));
        desk.undo();
        assert_eq!(all(&desk), is);
        // Without any selected it is what is typed next.
        desk.state.lock().select(Vec::new());
        desk.go(|cx| act("draw.size_72", cx));
        assert_eq!(desk.state.lock().text_style.style.font_size, 72.0);
        // Every line of the menus that puts a character in has one.
        let chars = ITEMS.iter().filter(|i| i.id.starts_with("draw.char_"));
        assert!(chars.into_iter().all(|i| character(i.id).is_some()));
    }
}

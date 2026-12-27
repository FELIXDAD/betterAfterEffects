//! Model values ⇄ the JSON the script prelude exchanges with the host, in AE
//! scripting units: numbers, arrays (`[x, y, z]`, `[r, g, b, a]`), seconds for
//! times, layer/item paths for references, `{text, fontSize, …}` for a
//! `TextDocument` and `{vertices, inTangents, outTangents, closed}` for a Shape.

use bae_model::{AutoKern, BaselineDirection, BaselineOption, BoxAlign, FirstBaseline};
use bae_model::{BezierPath, FeatherPoint, PrimPath, TextDocument, Time, Value, ValueType};
use bae_model::{LineOrientation, ParagraphStyle, TextJoin};
use bae_motion::text::TextStyleChange;
use serde_json::{Value as Json, json};

/// A model value as the script sees it.
pub fn to_js(v: &Value) -> Json {
    match v {
        Value::Float(f) => json!(f),
        Value::Int(i) => json!(i),
        Value::Bool(b) => json!(b),
        Value::String(s) | Value::Enum(s) => json!(s),
        Value::Vec2(a) => json!(a),
        Value::Vec3(a) => json!(a),
        Value::Color(c) => json!(c),
        Value::FloatList(l) => json!(l),
        Value::Time(t) => json!(t.as_seconds()),
        Value::FrameRate(r) => json!(r.as_f64()),
        Value::AssetRef(p) | Value::PrimRef(p) => json!(p.as_str()),
        Value::Bezier(b) => json!({
            "vertices": b.vertices,
            "inTangents": b.in_tangents,
            "outTangents": b.out_tangents,
            "closed": b.closed,
            "featherSegLocs": b.feather.iter().map(|f| f.segment).collect::<Vec<_>>(),
            "featherRelSegLocs": b.feather.iter().map(|f| f.t).collect::<Vec<_>>(),
            // Inner points have a negative radius (AE).
            "featherRadii": b.feather.iter()
                .map(|f| if f.inner { -f.radius } else { f.radius }).collect::<Vec<_>>(),
            "featherInterps": b.feather.iter().map(|f| u8::from(f.hold)).collect::<Vec<_>>(),
            "featherTensions": b.feather.iter().map(|f| f.tension).collect::<Vec<_>>(),
            "featherTypes": b.feather.iter().map(|f| u8::from(f.inner)).collect::<Vec<_>>(),
            "featherRelCornerAngles": b.feather.iter().map(|f| f.corner_angle).collect::<Vec<_>>(),
        }),
        // (Scripts have paths of drawings from Illustrator's own objects.)
        Value::Outline(o) => json!(**o),
        Value::Tiles(_) => Json::Null,
        Value::TextDocument(d) => text_to_js(d),
        Value::Bytes(_) => Json::Null,
    }
}

/// The [`TextDocument`] as a script reads it: its fields as the first
/// character has them, and the whole document (`_doc`), which comes back with
/// the script's changes ([`text_from_js`]).
pub fn text_to_js(d: &TextDocument) -> Json {
    let (s, p) = (&d.style, &d.paragraph);
    let mut o = json!({
        "_doc": serde_json::to_string(d).unwrap_or_default(),
        "text": d.text,
        "font": s.font,
        "fontSize": s.font_size,
        "applyFill": s.fill_color[3] > 0.0,
        "fillColor": &s.fill_color[..3],
        "applyStroke": s.stroke_color.is_some(),
        "strokeColor": s.stroke_color.or(s.stroke_off_color).map(|c| [c[0], c[1], c[2]]),
        "strokeWidth": s.stroke_width,
        "strokeOverFill": s.stroke_over_fill,
        "tracking": s.tracking,
        "leading": s.leading.unwrap_or(s.font_size * 1.2),
        "autoLeading": s.leading.is_none(),
        "baselineShift": s.baseline_shift,
        "horizontalScale": s.horizontal_scale / 100.0,
        "verticalScale": s.vertical_scale / 100.0,
        "tsume": s.tsume / 100.0,
        "fauxBold": s.faux_bold,
        "fauxItalic": s.faux_italic,
        "allCaps": s.all_caps,
        "smallCaps": s.small_caps,
        "superscript": s.baseline_option == BaselineOption::Superscript,
        "subscript": s.baseline_option == BaselineOption::Subscript,
        "fontCapsOption": if s.all_caps { ALL_CAPS } else if s.small_caps { SMALL_CAPS } else { 11012 },
        "fontBaselineOption": ae_number(&BASELINE_OPTIONS, s.baseline_option),
        "kerning": s.kerning,
        "autoKernType": match s.kerning {
            0.0 => ae_number(&AUTO_KERNS, s.auto_kern),
            _ => ae_number(&AUTO_KERNS, AutoKern::None),
        },
        "ligature": s.ligatures,
        "digitSet": if s.hindi_digits { HINDI_DIGITS } else { 12012 },
        "noBreak": s.no_break,
        "lineJoinType": ae_number(&LINE_JOINS, s.line_join),
        "baselineDirection": ae_number(&BASELINE_DIRECTIONS, s.baseline_direction),
    });
    let more = json!({
        "lineOrientation": if d.line_orientation == LineOrientation::Vertical { VERTICAL } else { 13212 },
        "paragraphCount": d.paragraph_starts().len(),
        "boxText": d.box_size.is_some(),
        "pointText": d.box_size.is_none(),
        "boxTextSize": d.box_size,
        "boxTextPos": d.box_size.map(|_| d.box_position.unwrap_or_default()),
    });
    // Only a text with a box has them (AE).
    let b = &d.text_box;
    let of_box = json!({
        "boxInsetSpacing": b.inset,
        "boxVerticalAlignment": ae_number(&BOX_ALIGNS, b.align),
        "boxFirstBaselineAlignment": ae_number(&FIRST_BASELINES, b.first_baseline),
        "boxFirstBaselineAlignmentMinimum": b.first_baseline_min,
        "boxAutoFitPolicy": 13412,
    });
    let mut paragraph = paragraph_to_js(p);
    // Of what its paragraphs are not alike in it says nothing (AE).
    for other in &d.paragraphs {
        let other = paragraph_to_js(&other.style);
        paragraph.retain(|name, v| other[name] == *v || name == "justification");
        if paragraph["justification"] != other["justification"] {
            paragraph["justification"] = json!(MULTIPLE_JUSTIFICATIONS);
        }
    }
    let of_box = d.box_size.map(|_| of_box);
    for more in [Some(Json::Object(paragraph)), Some(more), of_box]
        .into_iter()
        .flatten()
    {
        if let (Json::Object(o), Json::Object(more)) = (&mut o, more) {
            o.extend(more);
        }
    }
    o
}

fn paragraph_to_js(p: &ParagraphStyle) -> serde_json::Map<String, Json> {
    let justification = JUSTIFICATIONS.iter().find(|(v, _)| *v == p.justification);
    let fields = json!({
        "justification": justification.map(|(_, n)| *n),
        "startIndent": p.left_indent,
        "endIndent": p.right_indent,
        "firstLineIndent": p.first_line_indent,
        "spaceBefore": p.space_before,
        "spaceAfter": p.space_after,
        "leadingType": if p.top_leading { TOP_LEADING } else { 10812 },
        "everyLineComposer": p.every_line,
        "hangingRoman": p.hanging_punctuation,
        "direction": 10212,
        "composerEngine": 10413,
        "autoHyphenate": false,
    });
    match fields {
        Json::Object(fields) => fields,
        _ => unreachable!("an object"),
    }
}

/// `doc`, the text now, as a script's TextDocument leaves it: the text the
/// script read, when it read one, with the fields it wrote over all of it, or
/// over the characters it names.
pub(crate) fn text_from_js(doc: &TextDocument, o: &serde_json::Map<String, Json>) -> TextDocument {
    let mut doc = o
        .get("_doc")
        .and_then(Json::as_str)
        .and_then(|d| serde_json::from_str(d).ok())
        .unwrap_or_else(|| doc.clone());
    let number = |key: &str| o.get(key).and_then(Json::as_f64);
    let flag = |key: &str| o.get(key).and_then(Json::as_bool);
    let is = |key: &str, v: u32| number(key).map(|n| n == f64::from(v));
    let part = crate::text_ranges::range_of(o, &doc);
    let range = part.clone().unwrap_or(0..usize::MAX);
    if let (Some(t), Some(part)) = (o.get("text").and_then(Json::as_str), &part) {
        doc.replace_range(part.clone(), t);
    } else if let Some(t) = o.get("text").and_then(Json::as_str)
        && t != doc.text
    {
        // New text is all in the first character's style (AE).
        doc.set_text(t);
        let first = doc.style.clone();
        doc.edit_styles(0..usize::MAX, |s| s.clone_from(&first));
    }
    if let Some(vertical) = is("lineOrientation", VERTICAL) {
        doc.line_orientation = if vertical {
            LineOrientation::Vertical
        } else {
            LineOrientation::Horizontal
        };
    }
    let pair = |key: &str| match o.get(key).and_then(numbers).as_deref() {
        Some([x, y]) => Some([*x, *y]),
        _ => None,
    };
    if doc.box_size.is_some() || flag("boxText") == Some(true) {
        doc.box_size = pair("boxTextSize").or(doc.box_size);
        doc.box_position = pair("boxTextPos").or(doc.box_position);
    }
    let caps = number("fontCapsOption");
    // Kerning is between two characters and kept with the first: that of a
    // part begins with the one before it (AE).
    let kerning = TextStyleChange {
        auto_kern: number("autoKernType").and_then(|n| of_ae_number(&AUTO_KERNS, n)),
        kerning: number("kerning"),
        ..TextStyleChange::default()
    };
    TextStyleChange {
        reset_character: flag("resetCharStyle") == Some(true),
        reset_paragraph: flag("resetParagraphStyle") == Some(true),
        font: o.get("font").and_then(Json::as_str).map(str::to_owned),
        font_size: number("fontSize"),
        leading: number("leading"),
        auto_leading: flag("autoLeading"),
        tracking: number("tracking"),
        baseline_shift: number("baselineShift"),
        vertical_scale: number("verticalScale").map(|v| v * 100.0),
        horizontal_scale: number("horizontalScale").map(|v| v * 100.0),
        tsume: number("tsume").map(|v| v * 100.0),
        fill: flag("applyFill"),
        stroke: flag("applyStroke"),
        stroke_width: number("strokeWidth"),
        stroke_over_fill: flag("strokeOverFill"),
        faux_bold: flag("fauxBold"),
        faux_italic: flag("fauxItalic"),
        all_caps: caps.map(|n| n == f64::from(ALL_CAPS)),
        small_caps: caps.map(|n| n == f64::from(SMALL_CAPS)),
        baseline_direction: number("baselineDirection")
            .and_then(|n| of_ae_number(&BASELINE_DIRECTIONS, n)),
        baseline_option: number("fontBaselineOption")
            .and_then(|n| of_ae_number(&BASELINE_OPTIONS, n)),
        ligatures: flag("ligature"),
        hindi_digits: is("digitSet", HINDI_DIGITS),
        no_break: flag("noBreak"),
        line_join: number("lineJoinType").and_then(|n| of_ae_number(&LINE_JOINS, n)),
        hanging_punctuation: flag("hangingRoman"),
        top_leading: is("leadingType", TOP_LEADING),
        every_line: flag("everyLineComposer"),
        left_indent: number("startIndent"),
        right_indent: number("endIndent"),
        first_line_indent: number("firstLineIndent"),
        space_before: number("spaceBefore"),
        space_after: number("spaceAfter"),
        justification: number("justification")
            .and_then(|n| of_ae_number(&JUSTIFICATIONS, n))
            .map(str::to_owned),
        box_inset: number("boxInsetSpacing"),
        box_align: number("boxVerticalAlignment").and_then(|n| of_ae_number(&BOX_ALIGNS, n)),
        first_baseline: number("boxFirstBaselineAlignment")
            .and_then(|n| of_ae_number(&FIRST_BASELINES, n)),
        first_baseline_min: number("boxFirstBaselineAlignmentMinimum"),
        ..TextStyleChange::default()
    }
    .apply(&mut doc, range.clone());
    kerning.apply(&mut doc, range.start.saturating_sub(1)..range.end);
    let color = |key: &str| match o.get(key).and_then(numbers).as_deref() {
        Some([r, g, b, ..]) => Some([*r, *g, *b]),
        _ => None,
    };
    let (fill, stroke) = (color("fillColor"), color("strokeColor"));
    doc.edit_styles(range, |style| {
        if let Some([r, g, b]) = fill {
            style.fill_color = [r, g, b, style.fill_color[3]];
        }
        // The color of a stroke that is off is kept for when it is on (AE).
        if let Some([r, g, b]) = stroke {
            let c = Some([r, g, b, 1.0]);
            if style.stroke_color.is_some() {
                style.stroke_color = c;
            } else {
                style.stroke_off_color = c;
            }
        }
    });
    doc
}

/// AE's number of `v` in one of the tables below, and the other way round.
fn ae_number<T: PartialEq>(table: &[(T, u32)], v: T) -> Option<u32> {
    table.iter().find(|(x, _)| *x == v).map(|(_, n)| *n)
}
fn of_ae_number<T: Copy>(table: &[(T, u32)], n: f64) -> Option<T> {
    table
        .iter()
        .find(|(_, x)| f64::from(*x) == n)
        .map(|(v, _)| *v)
}

/// `FontCapsOption`, `DigitSet`, `LeadingType` and `LineOrientation` values
/// other than the first of each (AE 26.2).
const SMALL_CAPS: u32 = 11013;
const ALL_CAPS: u32 = 11014;
const HINDI_DIGITS: u32 = 12014;
const TOP_LEADING: u32 = 10813;
const VERTICAL: u32 = 13213;
const BASELINE_OPTIONS: [(BaselineOption, u32); 3] = [
    (BaselineOption::Normal, 11212),
    (BaselineOption::Superscript, 11213),
    (BaselineOption::Subscript, 11214),
];
/// AE's `BaselineDirection` numbers (AE 26.2): `BASELINE_WITH_STREAM` stands
/// Latin letters upright; `BASELINE_VERTICAL_ROTATED`, on their side, is what
/// `resetCharStyle` sets. New text: [`bae_motion::text::new_document`].
const BASELINE_DIRECTIONS: [(BaselineDirection, u32); 3] = [
    (BaselineDirection::UprightRoman, 11612),
    (BaselineDirection::Default, 11613),
    (BaselineDirection::TateChuYoko, 11614),
];
/// `ParagraphJustification` (AE 26.2), as `ParagraphStyle::justification`.
const MULTIPLE_JUSTIFICATIONS: u32 = 7412;
const JUSTIFICATIONS: [(&str, u32); 7] = [
    ("left", 7413),
    ("right", 7414),
    ("center", 7415),
    ("justify_last_left", 7416),
    ("justify_last_right", 7417),
    ("justify_last_center", 7418),
    ("justify_all", 7419),
];
const BOX_ALIGNS: [(BoxAlign, u32); 4] = [
    (BoxAlign::Top, 12812),
    (BoxAlign::Center, 12813),
    (BoxAlign::Bottom, 12814),
    (BoxAlign::Justify, 12815),
];
const FIRST_BASELINES: [(FirstBaseline, u32); 9] = [
    (FirstBaseline::Minimum, 13012),
    (FirstBaseline::Ascent, 13013),
    (FirstBaseline::CapHeight, 13014),
    (FirstBaseline::Leading, 13015),
    (FirstBaseline::XHeight, 13016),
    (FirstBaseline::EmBox, 13017),
    (FirstBaseline::Legacy, 13018),
    (FirstBaseline::MinimumAsian, 13019),
    (FirstBaseline::TypoAscent, 13020),
];
const AUTO_KERNS: [(AutoKern, u32); 3] = [
    (AutoKern::None, 11412),
    (AutoKern::Metrics, 11413),
    (AutoKern::Optical, 11414),
];
const LINE_JOINS: [(TextJoin, u32); 3] = [
    (TextJoin::Miter, 11812),
    (TextJoin::Round, 11813),
    (TextJoin::Bevel, 11814),
];

/// A zero value of `ty`, used as the template for effect parameters that have
/// no default.
pub fn zero_of(ty: ValueType) -> Option<Value> {
    Some(match ty {
        ValueType::Float => Value::Float(0.0),
        ValueType::Int => Value::Int(0),
        ValueType::Bool => Value::Bool(false),
        ValueType::String => Value::String(String::new()),
        ValueType::Vec2 => Value::Vec2([0.0; 2]),
        ValueType::Vec3 => Value::Vec3([0.0; 3]),
        ValueType::Color => Value::Color([0.0, 0.0, 0.0, 1.0]),
        ValueType::FloatList => Value::FloatList(Vec::new()),
        ValueType::Time => Value::Time(Time::ZERO),
        _ => return None,
    })
}

fn numbers(js: &Json) -> Option<Vec<f64>> {
    match js {
        Json::Array(a) => a.iter().map(Json::as_f64).collect(),
        Json::Number(n) => n.as_f64().map(|f| vec![f]),
        _ => None,
    }
}

fn number(js: &Json) -> Option<f64> {
    match js {
        Json::Bool(b) => Some(f64::from(u8::from(*b))),
        Json::Array(a) if a.len() == 1 => a[0].as_f64(),
        _ => js.as_f64(),
    }
}

fn expected(what: &str, js: &Json) -> String {
    format!("expected {what}, got {js}")
}

/// A script value converted to the type of `template` (the property's current
/// value). Without a template the JSON shape decides.
pub fn from_js(template: Option<&Value>, js: &Json) -> Result<Value, String> {
    let nums = || numbers(js).ok_or_else(|| expected("an array of numbers", js));
    let num = || number(js).ok_or_else(|| expected("a number", js));
    let text = || match js {
        Json::String(s) => Ok(s.clone()),
        Json::Number(n) => Ok(n.to_string()),
        _ => Err(expected("a string", js)),
    };
    Ok(match template {
        Some(Value::Float(_)) => Value::Float(num()?),
        Some(Value::Int(_)) => Value::Int(num()?.round() as i64),
        Some(Value::Bool(_)) => Value::Bool(match js {
            Json::Bool(b) => *b,
            // (AE rounds.)
            _ => num()? >= 0.5,
        }),
        Some(Value::String(_)) => Value::String(text()?),
        Some(Value::Enum(_)) => Value::Enum(text()?),
        Some(Value::Time(_)) => Value::Time(Time::from_seconds(num()?)),
        Some(Value::Vec2(_)) => match nums()?.as_slice() {
            [x, y, ..] => Value::Vec2([*x, *y]),
            _ => return Err(expected("[x, y]", js)),
        },
        Some(Value::Vec3(old)) => match nums()?.as_slice() {
            [x, y] => Value::Vec3([*x, *y, old[2]]),
            [x, y, z, ..] => Value::Vec3([*x, *y, *z]),
            _ => return Err(expected("[x, y, z]", js)),
        },
        Some(Value::Color(old)) => match nums()?.as_slice() {
            [r, g, b] => Value::Color([*r, *g, *b, old[3]]),
            [r, g, b, a, ..] => Value::Color([*r, *g, *b, *a]),
            _ => return Err(expected("[r, g, b, a]", js)),
        },
        Some(Value::FloatList(_)) => Value::FloatList(nums()?),
        Some(Value::PrimRef(_)) => Value::PrimRef(path_of(js)?),
        Some(Value::AssetRef(_)) => Value::AssetRef(path_of(js)?),
        Some(Value::TextDocument(doc)) => {
            let mut doc = doc.clone();
            match js {
                Json::String(s) => doc.set_text(s),
                Json::Object(o) => *doc = text_from_js(&doc, o),
                _ => return Err(expected("a string or a TextDocument", js)),
            }
            Value::TextDocument(doc)
        }
        Some(Value::Bezier(_)) => {
            let pts = |k: &str| -> Result<Vec<[f64; 2]>, String> {
                let a = js
                    .get(k)
                    .and_then(Json::as_array)
                    .ok_or_else(|| expected("a Shape", js))?;
                a.iter()
                    .map(|p| match numbers(p).as_deref() {
                        Some([x, y, ..]) => Ok([*x, *y]),
                        _ => Err(expected("[x, y]", p)),
                    })
                    .collect()
            };
            let vertices = pts("vertices")?;
            let tangents = |name| -> Result<Vec<[f64; 2]>, String> {
                if js
                    .get(name)
                    .is_none_or(|v| v.is_null() || v.as_array().is_some_and(Vec::is_empty))
                {
                    return Ok(vec![[0.0; 2]; vertices.len()]);
                }
                let values = pts(name)?;
                if values.len() != vertices.len() {
                    return Err(format!("{name} needs one tangent per vertex"));
                }
                Ok(values)
            };
            Value::Bezier(
                BezierPath {
                    in_tangents: tangents("inTangents")?,
                    out_tangents: tangents("outTangents")?,
                    closed: js.get("closed").and_then(Json::as_bool).unwrap_or(true),
                    feather: feather_from_js(js, vertices.len())?,
                    vertices,
                }
                .into(),
            )
        }
        // (A drawing's path: by Illustrator's own objects, not as a property.)
        Some(Value::FrameRate(_) | Value::Bytes(_) | Value::Outline(_) | Value::Tiles(_)) => {
            return Err("this property cannot be set from a script".into());
        }
        None => match js {
            Json::Bool(b) => Value::Bool(*b),
            Json::String(s) => Value::String(s.clone()),
            Json::Number(_) => Value::Float(num()?),
            Json::Array(_) => match nums()?.as_slice() {
                [x, y] => Value::Vec2([*x, *y]),
                [x, y, z] => Value::Vec3([*x, *y, *z]),
                [r, g, b, a] => Value::Color([*r, *g, *b, *a]),
                _ => Value::FloatList(nums()?),
            },
            _ => return Err(expected("a value", js)),
        },
    })
}

/// A Shape's feather points: as many as it has `featherSegLocs`, what a
/// shorter list leaves out at AE's defaults (AE 26.2.1).
fn feather_from_js(js: &Json, vertices: usize) -> Result<Vec<FeatherPoint>, String> {
    let list = |k: &str| match js.get(k) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(v) => numbers(v).ok_or_else(|| expected("an array of numbers", v)),
    };
    let (segments, places) = (list("featherSegLocs")?, list("featherRelSegLocs")?);
    let (radii, holds) = (list("featherRadii")?, list("featherInterps")?);
    let (tensions, types) = (list("featherTensions")?, list("featherTypes")?);
    let angles = list("featherRelCornerAngles")?;
    let at = |l: &[f64], i: usize, or: f64| l.get(i).copied().unwrap_or(or);
    let mut points = Vec::with_capacity(segments.len());
    for (i, segment) in segments.iter().enumerate() {
        if !(0.0..vertices as f64).contains(segment) {
            return Err(format!("featherSegLocs: the path has no segment {segment}"));
        }
        let (inner, radius) = (at(&types, i, 0.0) == 1.0, at(&radii, i, 0.0));
        if (inner && radius > 0.0) || (!inner && radius < 0.0) {
            return Err(format!(
                "featherRadii: {radius} is not the radius of an {} feather point",
                if inner { "inner" } else { "outer" }
            ));
        }
        points.push(FeatherPoint {
            segment: *segment as u32,
            t: at(&places, i, 0.5).clamp(0.0, 1.0),
            radius: radius.abs(),
            tension: at(&tensions, i, 0.0),
            hold: at(&holds, i, 0.0) == 1.0,
            inner,
            corner_angle: at(&angles, i, 0.0),
        });
    }
    Ok(points)
}

fn path_of(js: &Json) -> Result<PrimPath, String> {
    let s = js.as_str().ok_or_else(|| expected("a layer", js))?;
    PrimPath::new(s).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_in_ae_units() {
        let v = from_js(Some(&Value::Vec3([0.0, 0.0, 5.0])), &json!([10, 20])).unwrap();
        assert_eq!(v, Value::Vec3([10.0, 20.0, 5.0]));
        let c = from_js(Some(&Value::Color([0.0, 0.0, 0.0, 0.5])), &json!([1, 0, 0])).unwrap();
        assert_eq!(c, Value::Color([1.0, 0.0, 0.0, 0.5]));
        assert_eq!(
            from_js(Some(&Value::Int(0)), &json!(2.6)).unwrap(),
            Value::Int(3)
        );
        assert_eq!(to_js(&Value::Time(Time::from_seconds(1.5))), json!(1.5));
        assert!(from_js(Some(&Value::Vec2([0.0; 2])), &json!("x")).is_err());
    }
}

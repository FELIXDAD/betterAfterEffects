//! Model values ⇄ the JSON the script prelude exchanges with the host, in AE
//! scripting units: numbers, arrays (`[x, y, z]`, `[r, g, b, a]`), seconds for
//! times, layer/item paths for references, `{text, fontSize, …}` for a
//! `TextDocument` and `{vertices, inTangents, outTangents, closed}` for a Shape.

use bae_model::{AutoKern, BaselineDirection, TextJoin};
use bae_model::{BezierPath, PrimPath, Time, Value, ValueType};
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
        }),
        Value::TextDocument(d) => json!({
            "text": d.text,
            "font": d.style.font,
            "fontSize": d.style.font_size,
            "fillColor": &d.style.fill_color[..3],
            "strokeColor": d.style.stroke_color.map(|c| [c[0], c[1], c[2]]),
            "strokeWidth": d.style.stroke_width,
            "justification": JUSTIFICATIONS.iter().find(|(v, _)| *v == d.paragraph.justification).map(|(_, n)| *n),
            "boxText": d.box_size.is_some(),
            "pointText": d.box_size.is_none(),
            "boxTextSize": d.box_size,
            "boxTextPos": d.box_size.map(|_| d.box_position.unwrap_or_default()),
            "applyFill": true,
            "applyStroke": d.style.stroke_color.is_some(),
            "baselineDirection": BASELINE_DIRECTIONS.iter().find(|(v, _)| *v == d.style.baseline_direction).map(|(_, n)| *n),
            "lineJoinType": LINE_JOINS.iter().find(|(v, _)| *v == d.style.line_join).map(|(_, n)| *n),
            "autoKernType": AUTO_KERNS.iter().find(|(v, _)| *v == d.style.auto_kern).map(|(_, n)| *n),
        }),
        Value::Bytes(_) => Json::Null,
    }
}

/// AE's `BaselineDirection` numbers (AE 26.2): `BASELINE_WITH_STREAM` stands
/// Latin letters upright; `BASELINE_VERTICAL_ROTATED`, on their side, is what
/// `resetCharStyle` sets. New text: [`bae_motion::text::new_document`].
const BASELINE_DIRECTIONS: [(BaselineDirection, u32); 3] = [
    (BaselineDirection::UprightRoman, 11612),
    (BaselineDirection::Default, 11613),
    (BaselineDirection::TateChuYoko, 11614),
];
/// `ParagraphJustification` (AE 26.2), as `ParagraphStyle::justification`.
const JUSTIFICATIONS: [(&str, u32); 7] = [
    ("left", 7413),
    ("right", 7414),
    ("center", 7415),
    ("justify_last_left", 7416),
    ("justify_last_right", 7417),
    ("justify_last_center", 7418),
    ("justify_all", 7419),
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
            _ => num()? != 0.0,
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
                Json::Object(o) => {
                    if let Some(t) = o.get("text").and_then(Json::as_str) {
                        doc.set_text(t);
                    }
                    let pair = |key: &str| match o.get(key).and_then(numbers).as_deref() {
                        Some([x, y]) => Some([*x, *y]),
                        _ => None,
                    };
                    if o.get("boxText") == Some(&Json::Bool(true))
                        && let Some(size) = pair("boxTextSize")
                    {
                        doc.box_size = Some(size);
                        if let Some(position) = pair("boxTextPos") {
                            doc.box_position = Some(position);
                        }
                    }
                    if let Some((v, _)) = o
                        .get("justification")
                        .and_then(Json::as_f64)
                        .and_then(|n| JUSTIFICATIONS.iter().find(|(_, x)| f64::from(*x) == n))
                    {
                        doc.edit_paragraphs(0..usize::MAX, |p| p.justification = (*v).to_owned());
                    }
                    doc.edit_styles(0..usize::MAX, |style| {
                        if let Some(f) = o.get("font").and_then(Json::as_str) {
                            style.font = f.to_owned();
                        }
                        if let Some(s) = o.get("fontSize").and_then(Json::as_f64) {
                            style.font_size = s;
                        }
                        if let Some([r, g, b, ..]) = o.get("fillColor").and_then(numbers).as_deref()
                        {
                            style.fill_color = [*r, *g, *b, style.fill_color[3]];
                        }
                        if let Some([r, g, b, ..]) =
                            o.get("strokeColor").and_then(numbers).as_deref()
                        {
                            style.stroke_color = Some([*r, *g, *b, 1.0]);
                        }
                        if let Some(w) = o.get("strokeWidth").and_then(Json::as_f64) {
                            style.stroke_width = w;
                        }
                        if o.get("applyStroke") == Some(&Json::Bool(false)) {
                            style.stroke_color = None;
                        }
                        let number = |key: &str| o.get(key).and_then(Json::as_f64);
                        if let Some((v, _)) = number("baselineDirection").and_then(|n| {
                            BASELINE_DIRECTIONS.iter().find(|(_, x)| f64::from(*x) == n)
                        }) {
                            style.baseline_direction = *v;
                        }
                        if let Some((v, _)) = number("lineJoinType")
                            .and_then(|n| LINE_JOINS.iter().find(|(_, x)| f64::from(*x) == n))
                        {
                            style.line_join = *v;
                        }
                        if let Some((v, _)) = number("autoKernType")
                            .and_then(|n| AUTO_KERNS.iter().find(|(_, x)| f64::from(*x) == n))
                        {
                            style.auto_kern = *v;
                        }
                    });
                }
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
            Value::Bezier(BezierPath {
                in_tangents: tangents("inTangents")?,
                out_tangents: tangents("outTangents")?,
                closed: js.get("closed").and_then(Json::as_bool).unwrap_or(true),
                vertices,
                feather: Vec::new(),
            })
        }
        Some(Value::FrameRate(_) | Value::Bytes(_)) => {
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

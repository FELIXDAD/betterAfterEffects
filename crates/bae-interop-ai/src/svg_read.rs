//! Read local SVG geometry as editable artwork. No scripting or external resources.
use crate::OpenedDrawing;
use bae_draw::{NewArt, NewArtboard, NewKind};
use bae_model::Value;
use kurbo::{Affine, BezPath, Ellipse, Rect, Shape};
use roxmltree::Node;

fn numbers(s: &str) -> Vec<f64> {
    s.split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .collect()
}
fn length(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches("px").trim_end_matches("pt");
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn property<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let css = node
        .attribute("style")
        .unwrap_or_default()
        .split(';')
        .rev()
        .filter_map(|v| v.split_once(':'));
    css.into_iter()
        .find(|(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim())
        .or_else(|| node.attribute(name))
}

fn transform(s: &str) -> Affine {
    let mut m = Affine::IDENTITY;
    for part in s.split(')') {
        let Some((key, args)) = part.trim().split_once('(') else {
            continue;
        };
        m *= match (key.trim(), numbers(args).as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Affine::new([*a, *b, *c, *d, *e, *f]),
            ("translate", [x, y]) => Affine::translate((*x, *y)),
            ("translate", [x]) => Affine::translate((*x, 0.)),
            ("rotate", [r]) => Affine::rotate(r.to_radians()),
            ("rotate", [r, x, y]) => Affine::rotate_about(r.to_radians(), (*x, *y)),
            ("scale", [x, y]) => Affine::scale_non_uniform(*x, *y),
            ("scale", [n]) => Affine::scale(*n),
            _ => Affine::IDENTITY,
        };
    }
    m
}

fn color(s: &str) -> Option<[f64; 4]> {
    let lower = s.to_ascii_lowercase();
    let hex = match lower.as_str() {
        "none" | "transparent" => return None,
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "008000",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "gray" | "grey" => "808080",
        "cyan" => "00ffff",
        "magenta" => "ff00ff",
        "orange" => "ffa500",
        "purple" => "800080",
        s if s.starts_with("rgb") => {
            let (_, rest) = s.split_once('(')?;
            let n = numbers(rest.trim_end_matches(')'));
            return Some([
                *n.first()? / 255.,
                *n.get(1)? / 255.,
                *n.get(2)? / 255.,
                n.get(3).copied().unwrap_or(1.),
            ]);
        }
        s => s.strip_prefix('#').unwrap_or("000000"),
    };
    let mut rgba = [1.; 4];
    if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.is_ascii() {
        return None;
    }
    let digits = if hex.len() > 4 { 2 } else { 1 };
    for (i, c) in rgba.iter_mut().take(hex.len() / digits).enumerate() {
        let value = u8::from_str_radix(&hex[i * digits..(i + 1) * digits], 16).ok()?;
        *c = f64::from(value) / if digits == 1 { 15. } else { 255. };
    }
    Some(rgba)
}

fn path(node: Node<'_, '_>) -> Option<BezPath> {
    let n = |k| node.attribute(k).and_then(length).unwrap_or_default();
    match node.tag_name().name() {
        "path" => BezPath::from_svg(node.attribute("d")?).ok(),
        "rect" => {
            Some(Rect::from_origin_size((n("x"), n("y")), (n("width"), n("height"))).to_path(0.1))
        }
        "circle" | "ellipse" => {
            let r = if node.has_attribute("r") {
                (n("r"), n("r"))
            } else {
                (n("rx"), n("ry"))
            };
            Some(Ellipse::new((n("cx"), n("cy")), r, 0.).to_path(0.1))
        }
        "line" => {
            let mut path = BezPath::new();
            path.move_to((n("x1"), n("y1")));
            path.line_to((n("x2"), n("y2")));
            Some(path)
        }
        "polyline" | "polygon" => {
            let mut path = BezPath::new();
            for (i, p) in numbers(node.attribute("points")?)
                .chunks_exact(2)
                .enumerate()
            {
                if i == 0 {
                    path.move_to((p[0], p[1]));
                } else {
                    path.line_to((p[0], p[1]));
                }
            }
            if node.has_tag_name("polygon") && !path.is_empty() {
                path.close_path();
            }
            Some(path)
        }
        _ => None,
    }
}

fn object(n: Node<'_, '_>, m: Affine) -> Option<NewArt> {
    if property(n, "display") == Some("none") || property(n, "visibility") == Some("hidden") {
        return None;
    }
    let m = m * transform(n.attribute("transform").unwrap_or_default());
    let mut set = std::collections::BTreeMap::new();
    if let Some(alpha) = property(n, "opacity").and_then(length) {
        set.insert(
            "transform:opacity".into(),
            Value::Float(100. * alpha.clamp(0., 1.)),
        );
    }
    let kind = if n.has_tag_name("g") || n.has_tag_name("svg") {
        let objects: Vec<_> = n
            .children()
            .rev()
            .filter(|v| v.is_element())
            .filter_map(|v| object(v, m))
            .collect();
        if objects.is_empty() {
            return None;
        }
        NewKind::Group { objects }
    } else {
        let path = m * path(n)?;
        if path.is_empty() || !path.is_finite() {
            return None;
        }
        let attr = |k: &str| n.ancestors().find_map(|v| property(v, k));
        for (ink, default) in [("fill", "black"), ("stroke", "none")] {
            if let Some(mut c) = color(attr(ink).unwrap_or(default)) {
                c[3] *= attr(&format!("{ink}-opacity"))
                    .and_then(length)
                    .unwrap_or(1.);
                set.insert(format!("{ink}:kind"), Value::Enum("color".into()));
                set.insert(format!("{ink}:color"), Value::Color(c));
                if ink == "stroke" {
                    let width = attr("stroke-width").and_then(length).unwrap_or(1.);
                    set.insert(
                        "stroke:width".into(),
                        Value::Float(width * m.determinant().abs().sqrt()),
                    );
                }
            }
        }
        NewKind::Path {
            outline: bae_draw::new_outline(&path),
        }
    };
    Some(NewArt {
        kind,
        name: n.attribute("id").map(String::from),
        set,
        mask: None,
    })
}

pub fn open_svg(xml: &str) -> Result<OpenedDrawing, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("svg") {
        return Err("Expected SVG".into());
    }
    let view = numbers(root.attribute("viewBox").unwrap_or_default());
    let width = root
        .attribute("width")
        .and_then(length)
        .unwrap_or_else(|| view.get(2).copied().unwrap_or(300.));
    let height = root
        .attribute("height")
        .and_then(length)
        .unwrap_or_else(|| view.get(3).copied().unwrap_or(150.));
    let mut m = Affine::IDENTITY;
    if let [x, y, w, h] = view.as_slice()
        && *w > 0.
        && *h > 0.
    {
        let scale = (width / w).min(height / h);
        m = Affine::translate(((width - w * scale) / 2., (height - h * scale) / 2.))
            * Affine::scale(scale)
            * Affine::translate((-x, -y));
    }
    let mut layer = object(root, m).ok_or("No supported paths in SVG")?;
    let NewKind::Group { objects } = layer.kind else {
        unreachable!()
    };
    layer.kind = NewKind::Layer { objects };
    Ok(OpenedDrawing {
        artboards: vec![NewArtboard {
            size: Some([width, height]),
            ..Default::default()
        }],
        layers: vec![layer],
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn svg_import_preserves_artboard_order_and_alpha() {
        let src = r##"<svg viewBox="1 2 80 40"><path d="M1 2L8 4L5 9Z"/><rect width="8" height="9" fill="#ff000080"/></svg>"##;
        let drawing = open_svg(src).unwrap();
        assert_eq!(drawing.artboards[0].size, Some([80., 40.]));
        let NewKind::Layer { objects } = &drawing.layers[0].kind else {
            panic!()
        };
        assert_eq!(objects.len(), 2);
        assert_eq!(
            objects[0].set["fill:color"],
            Value::Color([1., 0., 0., 128. / 255.])
        );
    }
}

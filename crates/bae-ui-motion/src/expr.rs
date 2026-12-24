//! Expression text the UI writes, as AE does: property references (Add
//! Expression, the expression pick whip) and the pick whip's dimension rules.

use std::ops::Range;

use bae_anim::Evaluator;
use bae_model::{PrimPath, PrimType, Stage, Time, Value};
use bae_motion::query;
use bae_ui::PanelContext;
use serde_json::json;

use crate::common;

/// An expression field's text and its selection (chars).
pub(crate) type Selection = (String, Range<usize>);

/// An expression pick whip being dragged. Also the egui drag-and-drop payload, so
/// the Effect Controls take the drop too.
#[derive(Clone, Debug)]
pub(crate) struct Whip {
    pub path: PrimPath,
    pub attr: String,
    /// The text being edited and its selection (chars) when the field was active:
    /// the reference replaces the selection. Otherwise it replaces the expression.
    pub insert: Option<Selection>,
}

fn js(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

/// A layer's own property (`transform.position`), an effect parameter
/// (`effect("Blur")(1)`) or a mask property (`mask("Mask 1").maskPath`).
fn property_ref(stage: &Stage, layer: &PrimPath, path: &PrimPath, attr: &str) -> Option<String> {
    if path == layer {
        let name = match attr {
            "transform:anchor_point" => "transform.anchorPoint",
            "transform:position" => "transform.position",
            "transform:position_x" => "transform.xPosition",
            "transform:position_y" => "transform.yPosition",
            "transform:position_z" => "transform.zPosition",
            "transform:scale" => "transform.scale",
            "transform:rotation" if common::is_3d(stage, layer) => "transform.zRotation",
            "transform:rotation" => "transform.rotation",
            "transform:rotation_x" => "transform.xRotation",
            "transform:rotation_y" => "transform.yRotation",
            "transform:orientation" => "transform.orientation",
            "transform:opacity" => "transform.opacity",
            "transform:point_of_interest" => "transform.pointOfInterest",
            "time_remap" => "timeRemap",
            "text:source" => "text.sourceText",
            _ => return None,
        };
        return Some(name.to_owned());
    }
    let prim = stage.prim(path)?;
    if let Some(shape) = shape_ref(stage, layer, path, prim.prim_type()?, attr) {
        return Some(shape);
    }
    let name = js(&query::display_name_of(stage, path));
    if prim.is_a(&PrimType::PUPPET_PIN) {
        return puppet_ref(stage, path, &name, attr);
    }
    if prim.is_a(&PrimType::EFFECT) {
        // The parameter's position as AE numbers it (`effect("Magnify")(6)`
        // is Feather): the same in every UI language and unambiguous where
        // names repeat; `effect(…)(n)` reads it back. An effect the app has
        // no definition of reads its parameter id.
        let id: u32 = attr.strip_prefix("param:")?.parse().ok()?;
        let of = query::static_value(&prim, "match_name");
        if of.as_ref().and_then(Value::as_str) == Some(bae_motion::puppet::PUPPET)
            && let Some(number) = ["expansion", "density"].get((id as usize).wrapping_sub(4))
        {
            return Some(format!("effect({name}).arap.mesh(1).{number}"));
        }
        let index = query::static_value(&prim, "match_name")
            .and_then(|m| m.as_str().map(str::to_owned))
            .and_then(|m| crate::effects::definition(&m))
            .map_or(Some(id as usize), |def| {
                crate::effects::param_position(&def, id)
            })?;
        return Some(format!("effect({name})({index})"));
    }
    if prim.is_a(&PrimType::MASK) {
        let prop = match attr {
            "path" => "maskPath",
            "feather" => "maskFeather",
            "opacity" => "maskOpacity",
            "expansion" => "maskExpansion",
            _ => return None,
        };
        return Some(format!("mask({name}).{prop}"));
    }
    None
}

/// A puppet pin's property as AE's pick whip writes it: `effect("Puppet").
/// arap.mesh("Mesh 1").deform("Puppet Pin 1").position`.
fn puppet_ref(stage: &Stage, pin: &PrimPath, name: &str, attr: &str) -> Option<String> {
    let text = |attr: &str| {
        let v = query::static_value(&stage.prim(pin)?, attr)?;
        v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
    };
    let effect = pin.parent()?;
    let starch = text("pin_type").as_deref() == Some("starch");
    let list = match text("pin_type").as_deref() {
        Some("overlap") => ".overlap",
        // AE has no expression name for this group.
        Some("starch") if bae_motion::puppet::is_legacy(stage, &effect) => "(\"Starch\")",
        _ => ".deform",
    };
    let property = match attr {
        "position" => "position",
        "scale" => "scale",
        "rotation" => "rotation",
        "pin_type" => "pinType",
        "in_front" => "inFront",
        "extent" => "extent",
        "amount" if starch => "amount",
        _ => return None,
    };
    let effect = js(&query::display_name_of(stage, &effect));
    let mesh = js(&text("mesh").unwrap_or_else(|| "Mesh 1".to_owned()));
    Some(format!(
        "effect({effect}).arap.mesh({mesh}){list}({name}).{property}"
    ))
}

/// A shape layer content property: `content("Group 1").content("Rectangle
/// Path 1").size`, `content("Group 1").transform.position` (the names the
/// expression engine reads, `bae-anim`'s prelude).
fn shape_ref(
    stage: &Stage,
    layer: &PrimPath,
    path: &PrimPath,
    ty: &PrimType,
    attr: &str,
) -> Option<String> {
    let prop = if *ty == PrimType::SHAPE_GROUP {
        let name = match attr.strip_prefix("transform:")? {
            "anchor_point" => "anchorPoint",
            "position" => "position",
            "scale" => "scale",
            "skew" => "skew",
            "skew_axis" => "skewAxis",
            "rotation" => "rotation",
            "opacity" => "opacity",
            _ => return None,
        };
        format!("transform.{name}")
    } else {
        let name = match (ty.as_str(), attr) {
            ("Rect" | "Ellipse", "size") => "size",
            ("Rect" | "Ellipse" | "Star", "position") => "position",
            ("Rect", "roundness") => "roundness",
            ("Star", "points") => "points",
            ("Star", "rotation") => "rotation",
            ("Star", "inner_radius") => "innerRadius",
            ("Star", "outer_radius") => "outerRadius",
            ("Star", "inner_roundness") => "innerRoundness",
            ("Star", "outer_roundness") => "outerRoundness",
            ("Path", "path") => "path",
            ("Fill" | "Stroke" | "GradientFill" | "GradientStroke", "opacity") => "opacity",
            ("Fill" | "Stroke", "color") => "color",
            ("Stroke" | "GradientStroke", "width") => "strokeWidth",
            ("Stroke" | "GradientStroke", "miter_limit") => "miterLimit",
            ("Stroke" | "GradientStroke", "dash_1") => "dash.dash",
            ("Stroke" | "GradientStroke", "gap_1") => "dash.gap",
            ("Stroke" | "GradientStroke", "dash_2") => "dash.dash2",
            ("Stroke" | "GradientStroke", "gap_2") => "dash.gap2",
            ("Stroke" | "GradientStroke", "dash_3") => "dash.dash3",
            ("Stroke" | "GradientStroke", "gap_3") => "dash.gap3",
            ("Stroke" | "GradientStroke", "dash_offset") => "dash.offset",
            ("Stroke" | "GradientStroke", "taper:units") => "taper.lengthUnits",
            ("Stroke" | "GradientStroke", "taper:start_length") => "taper.startLength",
            ("Stroke" | "GradientStroke", "taper:end_length") => "taper.endLength",
            ("Stroke" | "GradientStroke", "taper:start_width") => "taper.startWidth",
            ("Stroke" | "GradientStroke", "taper:end_width") => "taper.endWidth",
            ("Stroke" | "GradientStroke", "taper:start_ease") => "taper.startEase",
            ("Stroke" | "GradientStroke", "taper:end_ease") => "taper.endEase",
            ("Stroke" | "GradientStroke", "wave:amount") => "wave.amount",
            ("Stroke" | "GradientStroke", "wave:units") => "wave.units",
            ("Stroke" | "GradientStroke", "wave:wavelength") => "wave.wavelength",
            ("Stroke" | "GradientStroke", "wave:phase") => "wave.phase",
            ("GradientFill" | "GradientStroke", "gradient_scale") => "scale",
            ("GradientFill" | "GradientStroke", "gradient_rotation") => "rotation",
            ("GradientFill" | "GradientStroke", "start_point") => "startPoint",
            ("GradientFill" | "GradientStroke", "end_point") => "endPoint",
            ("GradientFill" | "GradientStroke", "highlight_length") => "highlightLength",
            ("GradientFill" | "GradientStroke", "highlight_angle") => "highlightAngle",
            ("ShapeOperator", "trim:start") => "start",
            ("ShapeOperator", "trim:end") => "end",
            ("ShapeOperator", "trim:offset") => "offset",
            ("ShapeOperator", "repeater:copies") => "copies",
            ("ShapeOperator", "repeater:offset") => "offset",
            _ => return None,
        };
        name.to_owned()
    };
    // `contents/Group_1/contents/Rect_1` under the layer.
    let rel = path
        .as_str()
        .strip_prefix(layer.as_str())?
        .strip_prefix('/')?;
    let mut at = layer.clone();
    let mut chain = String::new();
    let mut parts = rel.split('/');
    while let Some(folder) = parts.next() {
        if folder != "contents" {
            return None;
        }
        at = at.child(folder).ok()?.child(parts.next()?).ok()?;
        let name = js(&query::display_name_of(stage, &at));
        chain.push_str(&format!("content({name})."));
    }
    Some(format!("{chain}{prop}"))
}

/// How an expression on a property of `from` (a layer) refers to `target`'s
/// layer: `thisComp.layer("Name")`, or `comp("Comp").layer("Name")` in another
/// comp; `None` for `from` itself.
fn layer_ref(stage: &Stage, from: &PrimPath, target: &PrimPath) -> Option<String> {
    if target == from {
        return None;
    }
    let name = js(&query::display_name_of(stage, target));
    let comp = query::owning_comp(stage, target);
    Some(if comp == query::owning_comp(stage, from) {
        format!("thisComp.layer({name})")
    } else {
        let comp = comp.map_or_else(String::new, |c| query::display_name_of(stage, &c));
        format!("comp({}).layer({name})", js(&comp))
    })
}

/// The reference to `attr` of `path` (a property; a layer when `attr` is
/// `None`) from an expression on a property of layer `from`.
pub(crate) fn reference(
    stage: &Stage,
    from: &PrimPath,
    path: &PrimPath,
    attr: Option<&str>,
) -> Option<String> {
    let layer = query::owning_layer(stage, path)?;
    let Some(attr) = attr else {
        // An effect or a mask as a whole: effect("Blur"), mask("Mask 1").
        let whole = stage.prim(path).and_then(|v| {
            let name = js(&query::display_name_of(stage, path));
            if v.is_a(&PrimType::EFFECT) {
                Some(format!("effect({name})"))
            } else if v.is_a(&PrimType::MASK) {
                Some(format!("mask({name})"))
            } else {
                None
            }
        });
        let layer_part = layer_ref(stage, from, &layer);
        return Some(match (layer_part, whole) {
            (Some(l), Some(w)) => format!("{l}.{w}"),
            (None, Some(w)) => w,
            (Some(l), None) => l,
            (None, None) => "thisLayer".into(),
        });
    };
    let prop = property_ref(stage, &layer, path, attr)?;
    Some(match layer_ref(stage, from, &layer) {
        Some(l) => format!("{l}.{prop}"),
        None => prop,
    })
}

/// The expanded form uses the names from the current Timeline language.
fn pick_reference(
    stage: &Stage,
    from: &PrimPath,
    path: &PrimPath,
    attr: Option<&str>,
    compact: bool,
) -> Option<String> {
    let short = reference(stage, from, path, attr)?;
    if compact {
        return Some(short);
    }
    let layer = query::owning_layer(stage, path)?;
    let Some(attr) = attr else {
        return Some(short);
    };
    if path == &layer {
        let owner = layer_ref(stage, from, &layer).unwrap_or_else(|| "thisLayer".to_owned());
        let label = common::attr_label(None, attr, common::is_3d(stage, &layer));
        let property = js(&label);
        if attr.starts_with("transform:") {
            return Some(format!(
                "{owner}({})({property})",
                js(bae_ui::tr("Transform"))
            ));
        }
        if attr == "time_remap" {
            return Some(format!("{owner}({})", js(bae_ui::tr("Time Remap"))));
        }
    } else if stage.prim(path).is_some_and(|v| v.is_a(&PrimType::MASK)) {
        let label = match attr {
            "path" => "Mask Path",
            "feather" => "Mask Feather",
            "opacity" => "Mask Opacity",
            "expansion" => "Mask Expansion",
            _ => return Some(short),
        };
        let mask = reference(stage, from, path, None)?;
        return Some(format!("{mask}({})", js(bae_ui::tr(label))));
    }
    Some(short)
}

/// AE's expression for a new expression (Alt+click on the stopwatch, Animation
/// > Add Expression): the property's own reference.
pub(crate) fn default_expression(stage: &Stage, path: &PrimPath, attr: &str) -> String {
    query::owning_layer(stage, path)
        .and_then(|l| reference(stage, &l, path, Some(attr)))
        .unwrap_or_else(|| "value".into())
}

/// Number of values of a property (1 for a number, 2 for a point of a 2D layer).
pub(crate) fn dims(stage: &Stage, path: &PrimPath, value: &Value) -> usize {
    match value {
        Value::Vec2(_) => 2,
        Value::Vec3(_) if query::is_layer(stage, path) && !common::is_3d(stage, path) => 2,
        Value::Vec3(_) => 3,
        Value::Color(_) => 4,
        _ => 1,
    }
}

/// The pick whip's expression for a property of `owner` values linked to a
/// reference of `target` values: the reference, its first value
/// (`ref[0]`), or the values spread through `temp` (`[temp, temp]`,
/// `[temp[0], temp[1], temp[1]]`).
pub(crate) fn linked(reference: &str, owner: usize, target: usize) -> String {
    if owner == target || target == 0 {
        return reference.to_owned();
    }
    if owner == 1 {
        return format!("{reference}[0]");
    }
    let parts: Vec<String> = (0..owner)
        .map(|i| {
            if target == 1 {
                "temp".to_owned()
            } else {
                format!("temp[{}]", i.min(target - 1))
            }
        })
        .collect();
    format!("temp = {reference};\n[{}]", parts.join(", "))
}

/// `text` with the chars `range` replaced by `with`.
pub(crate) fn splice(text: &str, range: &Range<usize>, with: &str) -> String {
    let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
    let (a, b) = (
        byte(range.start.min(range.end)),
        byte(range.end.max(range.start)),
    );
    format!("{}{with}{}", &text[..a], &text[b..])
}

/// Drop the pick whip on `target` (a property, or a layer when `attr` is
/// `None`): the reference replaces the expression or the selection being edited.
pub(crate) fn link(
    cx: &mut PanelContext<'_>,
    eval: &mut Evaluator,
    whip: &Whip,
    target: &PrimPath,
    attr: Option<&str>,
    now: Time,
) {
    let stage = cx.stage;
    if *target == whip.path && attr == Some(whip.attr.as_str()) {
        return;
    }
    let Some(from) = query::owning_layer(stage, &whip.path) else {
        return;
    };
    let compact = crate::prefs::current(cx.resources)
        .bool("scripting_expressions.write_expression_pick_whip_in_plain_english");
    let Some(reference) = pick_reference(stage, &from, target, attr, compact) else {
        return;
    };
    let mut value_dims = |path: &PrimPath, attr: &str| {
        common::current_value(eval, stage, path, attr, now).map_or(0, |v| dims(stage, path, &v))
    };
    let owner = value_dims(&whip.path, &whip.attr);
    let text = match attr {
        Some(a) => linked(&reference, owner, value_dims(target, a)),
        None => reference,
    };
    let source = match &whip.insert {
        Some((buf, sel)) => splice(buf, sel, &text),
        None => text,
    };
    let enabled = query::attr_spec(stage, &whip.path, &whip.attr)
        .and_then(|s| s.expression.as_ref())
        .is_none_or(|e| e.enabled);
    let session = common::session(cx.resources);
    let group = (session.lock()).expression_group(&whip.path, &whip.attr);
    cx.invoke_with(
        "attr.set_expression",
        json!({"path": whip.path, "attr": whip.attr, "source": source, "enabled": enabled,
            "undo_group": group}),
    );
}

/// An expression on the clipboard (Edit ▸ Copy Expression Only, Copy with
/// Property Links): its property, relative to the property's layer, and its
/// text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CopiedExpression {
    /// The property's prim relative to its layer (`""`: the layer itself,
    /// `effects/Blur`, `contents/Group_1`).
    pub rel: String,
    pub attr: String,
    pub source: String,
}

/// `path` relative to its layer (`""` for the layer).
pub(crate) fn relative_to_layer(stage: &Stage, path: &PrimPath) -> Option<(PrimPath, String)> {
    let layer = query::owning_layer(stage, path)?;
    let rel = path
        .as_str()
        .strip_prefix(layer.as_str())?
        .trim_start_matches('/')
        .to_owned();
    Some((layer, rel))
}

/// AE's property link to `attr` of `path`: `comp("Comp 1").layer("A").…`, or
/// with `relative`, `thisComp.layer("A").…` (Copy with Relative Property
/// Links), so it follows the comp it is pasted into.
pub(crate) fn link_reference(
    stage: &Stage,
    path: &PrimPath,
    attr: &str,
    relative: bool,
) -> Option<String> {
    let layer = query::owning_layer(stage, path)?;
    let prop = property_ref(stage, &layer, path, attr)?;
    let name = js(&query::display_name_of(stage, &layer));
    let comp = if relative {
        "thisComp".to_owned()
    } else {
        let comp = query::owning_comp(stage, &layer)?;
        format!("comp({})", js(&query::display_name_of(stage, &comp)))
    };
    Some(format!("{comp}.layer({name}).{prop}"))
}

/// Edit ▸ Copy Expression Only: the expressions of the selected properties, or
/// of every property of the selected layers when no property is selected.
pub(crate) fn copy_expressions(
    stage: &Stage,
    props: &[(PrimPath, String)],
    layers: &[PrimPath],
) -> Vec<CopiedExpression> {
    let all: Vec<(PrimPath, String)> = if props.is_empty() {
        layers
            .iter()
            .flat_map(|l| crate::props::all_props(stage, l))
            .collect()
    } else {
        props.to_vec()
    };
    all.into_iter()
        .filter_map(|(path, attr)| {
            let source = query::attr_spec(stage, &path, &attr)?
                .expression
                .as_ref()?
                .source
                .clone();
            let (_, rel) = relative_to_layer(stage, &path)?;
            Some(CopiedExpression { rel, attr, source })
        })
        .collect()
}

/// Edit ▸ Copy with (Relative) Property Links on properties: a link to each.
pub(crate) fn copy_links(
    stage: &Stage,
    props: &[(PrimPath, String)],
    relative: bool,
) -> Vec<CopiedExpression> {
    props
        .iter()
        .filter_map(|(path, attr)| {
            let source = link_reference(stage, path, attr, relative)?;
            let (_, rel) = relative_to_layer(stage, path)?;
            Some(CopiedExpression {
                rel,
                attr: attr.clone(),
                source,
            })
        })
        .collect()
}

/// Copy with (Relative) Property Links on layers or layer contents: `tree`
/// (the copy of `root`) with every property that can be linked linked to the
/// original, so pasting makes linked copies.
pub(crate) fn link_tree(
    stage: &Stage,
    root: &PrimPath,
    tree: &mut bae_model::PrimTree,
    relative: bool,
) {
    let Some(layer) = query::owning_layer(stage, root) else {
        return;
    };
    let inside = format!("{root}/");
    for (path, attr) in crate::props::all_props(stage, &layer) {
        let rel = if path == *root {
            ""
        } else if let Some(rel) = path.as_str().strip_prefix(&inside) {
            rel
        } else {
            continue;
        };
        let animatable = stage
            .prim(&path)
            .is_some_and(|v| bae_model::schema::is_animatable(v.prim_type(), &attr));
        let Some(source) = animatable
            .then(|| link_reference(stage, &path, &attr, relative))
            .flatten()
        else {
            continue;
        };
        let mut node = &mut *tree;
        for name in rel.split('/').filter(|n| !n.is_empty()) {
            match node.children.iter().position(|c| c.name == name) {
                Some(i) => node = &mut node.children[i],
                None => break,
            }
        }
        if node.name != path.name() {
            continue;
        }
        node.spec.attrs.entry(attr.into()).or_default().expression =
            Some(bae_model::Expression::new(source));
    }
}

/// The `attr.set_expressions` items Paste makes of `clip`: on the selected
/// properties (one copied expression goes on all of them, several on the
/// matching ones), else on the same properties of the selected layers.
pub(crate) fn paste_items(
    stage: &Stage,
    clip: &[CopiedExpression],
    props: &[(PrimPath, String)],
    layers: &[PrimPath],
) -> Vec<serde_json::Value> {
    let animatable = |path: &PrimPath, attr: &str| {
        query::locked_layer_of(stage, path).is_none()
            && stage
                .prim(path)
                .is_some_and(|v| bae_model::schema::is_animatable(v.prim_type(), attr))
    };
    let mut items = Vec::new();
    if !props.is_empty() {
        for (path, attr) in props.iter().filter(|(p, a)| animatable(p, a)) {
            let rel = relative_to_layer(stage, path).map(|(_, r)| r);
            let found = match clip {
                [one] => Some(one),
                _ => clip
                    .iter()
                    .find(|c| c.attr == *attr && Some(&c.rel) == rel.as_ref())
                    .or_else(|| clip.iter().find(|c| c.attr == *attr)),
            };
            if let Some(c) = found {
                items.push(json!({"path": path, "attr": attr, "source": c.source}));
            }
        }
        return items;
    }
    for layer in layers {
        for c in clip {
            let path = if c.rel.is_empty() {
                Some(layer.clone())
            } else {
                PrimPath::new(&format!("{layer}/{}", c.rel)).ok()
            };
            if let Some(path) = path.filter(|p| animatable(p, &c.attr)) {
                items.push(json!({"path": path, "attr": c.attr, "source": c.source}));
            }
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_follows_the_pick_whip_dimension_rules() {
        let r = "thisComp.layer(\"A\").transform.position";
        assert_eq!(linked(r, 2, 2), r);
        assert_eq!(linked(r, 1, 2), format!("{r}[0]"));
        assert_eq!(linked("x", 2, 1), "temp = x;\n[temp, temp]");
        assert_eq!(linked("x", 3, 2), "temp = x;\n[temp[0], temp[1], temp[1]]");
        assert_eq!(linked("x", 2, 3), "temp = x;\n[temp[0], temp[1]]");
    }

    #[test]
    fn splice_replaces_the_selection() {
        assert_eq!(splice("a + b", &(4..5), "c"), "a + c");
        assert_eq!(splice("a + ", &(4..4), "時間"), "a + 時間");
        assert_eq!(splice("時間 b", &Range { start: 4, end: 3 }, "x"), "時間 x");
    }
}

//! `layer.null_controllers`: Layer ▸ Create / Animation ▸ Keyframe Assistant ▸
//! Null Controllers for Positional Points. As in AE 26, each selected point
//! (a layer's Position, an effect's point) gets a null above its layer, where
//! the point is now, with the layer's label, named
//! `<layer>: <group> > <property>`; the layer gets a Layer Control effect
//! named `<group> > <property>` pointing at the null, and the point an
//! expression that follows the null through it. A null of that name already
//! in the comp is reused, and so is the Layer Control. One undo step.

use std::sync::Arc;

use bae_app::Registry;
use bae_model::{
    Command, CommandError, EffectDef, LayerKind, PrimPath, PrimType, Transaction, Value,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;
use crate::util::{ensure_unlocked, fail, set};

const LAYER_CONTROL: &str = "ADBE Layer Control";

pub struct NullControllers {
    pub(crate) defs: Arc<Registry<EffectDef>>,
}

/// One point of [`NullControllers`].
#[derive(Deserialize, JsonSchema)]
pub struct PointNull {
    /// The point: a layer (`transform:position`), an effect (a 2D point
    /// parameter `param:NNNN`) or a shape layer point ([`point_kind`]).
    pub path: PrimPath,
    pub attr: String,
    /// The null's name (AE: "<layer>: <group> > <property>").
    pub null_name: String,
    /// The Layer Control's name on the point's layer (AE: "<group> >
    /// <property>").
    pub control_name: String,
    /// Where the point is in the comp now.
    pub position: [f64; 3],
    /// A 3D null (the point's layer is 3D).
    #[serde(default)]
    pub three_d: bool,
}

#[derive(Deserialize, JsonSchema)]
pub struct NullControllersParams {
    pub points: Vec<PointNull>,
}

/// Paths of the nulls, one per point (a reused one repeats).
#[derive(Clone, Debug, serde::Serialize, JsonSchema)]
pub struct NullControllersOutput {
    pub nulls: Vec<PrimPath>,
}

/// What kind of positional point a property is.
#[derive(Clone, Debug, PartialEq)]
pub enum PointKind {
    /// The layer's Position.
    Transform,
    /// An effect point or Puppet pin in layer pixels.
    Effect,
    /// A point on a placed raster. The controller is a 2D null even
    /// when the raster came from a 3D layer.
    CompEffect,
    /// A text animator's Position or Anchor Point: AE's generic point, whose
    /// value is the null's position as it is (no layer space).
    Generic,
    /// A shape layer point: a group's Position, a rectangle / ellipse / star
    /// Position, a gradient's Start / End Point. `groups`: the shape groups
    /// it sits in, outermost first.
    Shape { groups: Vec<PrimPath> },
}

/// The kind of `attr` of `path` as Null Controllers for Positional Points
/// takes it, if it is one.
pub fn point_kind(stage: &bae_model::Stage, path: &PrimPath, attr: &str) -> Option<PointKind> {
    let layer = query::owning_layer(stage, path)?;
    if *path == layer {
        return (attr == "transform:position").then_some(PointKind::Transform);
    }
    let ty = stage.prim(path)?.prim_type()?.clone();
    if (ty == PrimType::EFFECT && attr.starts_with("param:"))
        || (ty == PrimType::PUPPET_PIN && attr == "position")
    {
        return Some(if crate::effect::effects_in_comp_space(stage, &layer) {
            PointKind::CompEffect
        } else {
            PointKind::Effect
        });
    }
    if ty == PrimType::TEXT_ANIMATOR {
        return matches!(attr, "animator:position" | "animator:anchor_point")
            .then_some(PointKind::Generic);
    }
    let shape_point = match ty.as_str() {
        "ShapeGroup" => attr == "transform:position",
        "Rect" | "Ellipse" | "Star" => attr == "position",
        "GradientFill" | "GradientStroke" => matches!(attr, "start_point" | "end_point"),
        _ => false,
    };
    if !shape_point {
        return None;
    }
    let mut groups = Vec::new();
    let mut at = path.parent();
    while let Some(p) = at.filter(|p| *p != layer) {
        if stage
            .prim(&p)
            .is_some_and(|v| v.is_a(&PrimType::SHAPE_GROUP))
        {
            groups.push(p.clone());
        }
        at = p.parent();
    }
    groups.reverse();
    Some(PointKind::Shape { groups })
}

/// Where the point `attr` of `path` (not the layer's own Position) is in its
/// native space: shape groups are applied, placed effect points stay in comp pixels. `value`
/// gives evaluated values at the time wanted.
pub fn point_in_layer(
    stage: &bae_model::Stage,
    path: &PrimPath,
    attr: &str,
    value: &mut dyn FnMut(&PrimPath, &str) -> Option<Value>,
) -> Option<[f64; 2]> {
    let mut xy = |p: &PrimPath, a: &str, d: [f64; 2]| match value(p, a) {
        Some(Value::Vec2(v)) => v,
        Some(Value::Vec3([x, y, _])) => [x, y],
        Some(Value::Float(v)) => [v, v],
        _ => d,
    };
    let kind = point_kind(stage, path, attr)?;
    let [x, y] = xy(path, attr, [f64::NAN; 2]);
    if x.is_nan() {
        return None;
    }
    let mut m = bae_vector::kurbo::Affine::IDENTITY;
    if let PointKind::Shape { groups } = kind {
        for g in &groups {
            let t = bae_vector::content::GroupTransform {
                anchor_point: xy(g, "transform:anchor_point", [0.0; 2]),
                position: xy(g, "transform:position", [0.0; 2]),
                scale: xy(g, "transform:scale", [100.0; 2]),
                skew: xy(g, "transform:skew", [0.0; 2])[0],
                skew_axis: xy(g, "transform:skew_axis", [0.0; 2])[0],
                rotation: xy(g, "transform:rotation", [0.0; 2])[0],
                opacity: 100.0,
            };
            m *= t.matrix();
        }
    }
    let p = m * bae_vector::kurbo::Point::new(x, y);
    Some([p.x, p.y])
}

/// Maps a layer-space point into a shape group's space: the inverse of
/// `T(position) · R(rotation) · K(skew, axis) · S(scale) · T(−anchor)`, with
/// the skew as BAE draws group transforms (`bae_vector::GroupTransform`).
const TO_GROUP: &str = "function __rot(p, a) {
  var r = a * Math.PI / 180, c = Math.cos(r), s = Math.sin(r);
  return [c * p[0] - s * p[1], s * p[0] + c * p[1]];
}
function __toGroup(t, q) {
  var pos = t.position.value, an = t.anchorPoint.value, sc = t.scale.value;
  var p = __rot([q[0] - pos[0], q[1] - pos[1]], -t.rotation.value);
  var ax = t.skewAxis.value, k = Math.tan(-t.skew.value * Math.PI / 180);
  p = __rot(p, ax);
  p = __rot([p[0] - k * p[1], p[1]], -ax);
  return [p[0] * 100 / sc[0] + an[0], p[1] * 100 / sc[1] + an[1]];
}
";

/// The expression that makes the point follow the null its layer's
/// `control` Layer Control points at.
pub fn link_expression(stage: &bae_model::Stage, kind: &PointKind, control: &str) -> String {
    let control = serde_json::to_string(control).unwrap();
    match kind {
        PointKind::Transform => format!(
            "var n = effect({control})(1);\nvar p = n.toWorld(n.anchorPoint);\nhasParent ? parent.fromWorld(p) : p"
        ),
        PointKind::Generic => {
            format!("var n = effect({control})(1);\nn.toWorld(n.anchorPoint)")
        }
        PointKind::CompEffect => {
            format!("var n = effect({control})(1);\nvar p = n.toComp(n.anchorPoint);\n[p[0], p[1]]")
        }
        PointKind::Effect => format!(
            "var n = effect({control})(1);\nvar p = fromComp(n.toComp(n.anchorPoint));\n[p[0], p[1]]"
        ),
        PointKind::Shape { groups } => {
            let mut out = format!(
                "{TO_GROUP}var n = effect({control})(1);\nvar p = fromComp(n.toComp(n.anchorPoint));\n"
            );
            let mut chain = String::new();
            for g in groups {
                let name = serde_json::to_string(&query::display_name_of(stage, g)).unwrap();
                if !chain.is_empty() {
                    chain.push('.');
                }
                chain.push_str(&format!("content({name})"));
                out.push_str(&format!("p = __toGroup({chain}.transform, p);\n"));
            }
            out.push_str("[p[0], p[1]]");
            out
        }
    }
}

impl Command for NullControllers {
    type Params = NullControllersParams;
    type Output = NullControllersOutput;
    const ID: &'static str = "layer.null_controllers";
    const TITLE: &'static str = "Create Control Nulls For Position Points";
    const DESCRIPTION: &'static str = "Null Controllers for Positional Points: a null per point (layer Position, effect point, shape group / rectangle / ellipse / star Position, gradient Start / End Point) where the point is, a Layer Control on the point's layer pointing at it, and an expression making the point follow the null.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<Self::Output, CommandError> {
        if p.points.is_empty() {
            return Err(fail("no points given"));
        }
        let def = crate::effect::find_def(&self.defs, LAYER_CONTROL)
            .ok_or_else(|| fail("Layer Control missing"))?;
        let mut nulls = Vec::new();
        for point in p.points {
            let layer = query::owning_layer(tx.stage(), &point.path)
                .ok_or_else(|| fail(format!("{} is not in a layer", point.path)))?;
            ensure_unlocked(tx.stage(), [&layer])?;
            let kind = point_kind(tx.stage(), &point.path, &point.attr).ok_or_else(|| {
                fail(format!(
                    "{}.{} is not a positional point",
                    point.path, point.attr
                ))
            })?;
            let source = link_expression(tx.stage(), &kind, &point.control_name);
            let comp = query::owning_comp(tx.stage(), &layer)
                .ok_or_else(|| fail("the layer is not in a comp"))?;
            let layers = query::comp_layers(tx.stage(), &comp);
            let existing = layers
                .iter()
                .find(|l| query::display_name_of(tx.stage(), l) == point.null_name)
                .cloned();
            let null = match existing {
                Some(n) => n,
                None => {
                    let index = layers.iter().position(|l| *l == layer);
                    let params = crate::layer::CreateLayerParams {
                        comp: comp.clone(),
                        kind: LayerKind::Null,
                        name: Some(point.null_name.clone()),
                        source: None,
                        index,
                        color: None,
                        solids_folder_name: None,
                        solids_folder_label: None,
                        size: None,
                        pixel_aspect: None,
                        text: None,
                        font_size: None,
                        shape: None,
                        position: None,
                        defaults: crate::layer::NewLayerDefaults::default(),
                        camera: None,
                        light: None,
                        position_3d: None,
                        point_of_interest: None,
                    };
                    let null = crate::CreateLayer.run(tx, params)?.path;
                    let label = tx
                        .stage()
                        .prim(&layer)
                        .and_then(|v| query::static_value(&v, "label"));
                    if let Some(label) = label {
                        set(tx, &null, "label", label)?;
                    }
                    set(tx, &null, "three_d", Value::Bool(point.three_d))?;
                    // AE centers the 100×100 null's anchor on the point.
                    set(
                        tx,
                        &null,
                        "transform:anchor_point",
                        Value::Vec3([50.0, 50.0, 0.0]),
                    )?;
                    let [x, y, z] = point.position;
                    let z = if point.three_d { z } else { 0.0 };
                    set(tx, &null, "transform:position", Value::Vec3([x, y, z]))?;
                    null
                }
            };
            let control = crate::effect::effects_of(tx.stage(), &layer)
                .into_iter()
                .find(|e| {
                    query::display_name_of(tx.stage(), e) == point.control_name
                        && tx
                            .stage()
                            .prim(e)
                            .and_then(|v| query::static_value(&v, "match_name"))
                            .and_then(|v| v.as_str().map(|s| s == LAYER_CONTROL))
                            .unwrap_or(false)
                });
            let control = match control {
                Some(c) => c,
                None => {
                    let c = crate::effect::add_instance(tx, &layer, &def, None)?;
                    set(tx, &c, "name", Value::String(point.control_name.clone()))?;
                    c
                }
            };
            set(
                tx,
                &control,
                &bae_model::effect::param_attr(1),
                Value::PrimRef(null.clone()),
            )?;
            bae_model::commands::SetExpression.run(
                tx,
                bae_model::commands::SetExpressionParams {
                    path: point.path,
                    attr: point.attr,
                    source: Some(source),
                    enabled: true,
                },
            )?;
            nulls.push(null);
        }
        Ok(NullControllersOutput { nulls })
    }
}

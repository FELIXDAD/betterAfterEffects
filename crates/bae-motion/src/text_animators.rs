//! Text animator commands for the UI (AE Animation > Animate Text, the Timeline's
//! Animate / Add menus): `text.animate`, `text.add_selector`,
//! `text.remove_animators`. Each is one undo step; they build on bae-model's
//! `text.create_animator` (#260).

use bae_model::ColdSort as _;
use bae_model::commands::{
    CreatePrim, CreatePrimParams, CreateTextAnimator, CreateTextAnimatorParams, PathOutput,
};
use bae_model::schema::TEXT_AXIS_PREFIX;
use bae_model::{Command, CommandError, PrimPath, PrimType, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{fail, set};

/// The `animators` folder of a text layer.
pub const ANIMATORS: &str = "animators";

/// Animator properties by AE's Animate Text item: (attribute, the value AE
/// adds it with). Skew comes with Skew Axis; All Transform Properties is AE's
/// seven.
pub fn animator_properties(property: &str) -> Option<Vec<(&'static str, Value)>> {
    let one = |attr: &'static str, v: Value| Some(vec![(attr, v)]);
    let skew = || {
        vec![
            ("animator:skew", Value::Float(0.0)),
            ("animator:skew_axis", Value::Float(0.0)),
        ]
    };
    // AE adds colours as red.
    let red = Value::Color([1.0, 0.0, 0.0, 1.0]);
    match property {
        "anchor_point" => one("animator:anchor_point", Value::Vec3([0.0; 3])),
        "position" => one("animator:position", Value::Vec3([0.0; 3])),
        "scale" => one("animator:scale", Value::Vec3([100.0; 3])),
        "skew" => Some(skew()),
        "rotation" => one("animator:rotation", Value::Float(0.0)),
        "opacity" => one("animator:opacity", Value::Float(100.0)),
        "all_transform" => {
            let mut all = vec![
                ("animator:anchor_point", Value::Vec3([0.0; 3])),
                ("animator:position", Value::Vec3([0.0; 3])),
                ("animator:scale", Value::Vec3([100.0; 3])),
            ];
            all.extend(skew());
            all.extend([
                ("animator:rotation", Value::Float(0.0)),
                ("animator:opacity", Value::Float(100.0)),
            ]);
            Some(all)
        }
        "fill_rgb" => one("animator:fill_color", red),
        "fill_hue" => one("animator:fill_hue", Value::Float(0.0)),
        "fill_saturation" => one("animator:fill_saturation", Value::Float(0.0)),
        "fill_brightness" => one("animator:fill_brightness", Value::Float(0.0)),
        "fill_opacity" => one("animator:fill_opacity", Value::Float(100.0)),
        "stroke_rgb" => one("animator:stroke_color", red),
        "stroke_hue" => one("animator:stroke_hue", Value::Float(0.0)),
        "stroke_saturation" => one("animator:stroke_saturation", Value::Float(0.0)),
        "stroke_brightness" => one("animator:stroke_brightness", Value::Float(0.0)),
        "stroke_opacity" => one("animator:stroke_opacity", Value::Float(100.0)),
        "stroke_width" => one("animator:stroke_width", Value::Float(0.0)),
        // AE adds Tracking Type with it.
        "tracking" => Some(vec![
            (
                "animator:tracking_type",
                Value::Enum("before_and_after".into()),
            ),
            ("animator:tracking", Value::Float(0.0)),
        ]),
        "tracking_type" => one(
            "animator:tracking_type",
            Value::Enum("before_and_after".into()),
        ),
        "line_spacing" => one("animator:line_spacing", Value::Vec2([0.0; 2])),
        // AE adds Line Anchor at 50 % (tracking centred on each line).
        "line_anchor" => one("animator:line_anchor", Value::Float(50.0)),
        // AE adds Character Alignment and Range with either character
        // property.
        "character_offset" | "character_value" => Some(vec![
            (
                "animator:character_alignment",
                Value::Enum("left_or_top".into()),
            ),
            (
                "animator:character_range",
                Value::Enum("preserve_case_digits".into()),
            ),
            if property == "character_offset" {
                ("animator:character_offset", Value::Float(0.0))
            } else {
                ("animator:character_value", Value::Float(0.0))
            },
        ]),
        "blur" => one("animator:blur", Value::Vec2([0.0; 2])),
        _ => None,
    }
}

/// The animators of a text layer, in order.
pub fn animators_of(stage: &bae_model::Stage, layer: &PrimPath) -> Vec<PrimPath> {
    layer
        .child(ANIMATORS)
        .map(|f| {
            stage
                .children(&f)
                .into_iter()
                .filter(|p| {
                    stage
                        .prim(p)
                        .is_some_and(|v| v.is_a(&PrimType::TEXT_ANIMATOR))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The selectors of an animator, in order.
pub fn selectors_of(stage: &bae_model::Stage, animator: &PrimPath) -> Vec<PrimPath> {
    stage
        .children(animator)
        .into_iter()
        .filter(|p| {
            stage
                .prim(p)
                .is_some_and(|v| v.is_a(&PrimType::TEXT_SELECTOR))
        })
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AnimatorsOutput {
    /// The animators that got the property (new or given).
    pub animators: Vec<PrimPath>,
}

// ---------------------------------------------------------------------------

pub struct AnimateText;

#[derive(Deserialize, JsonSchema)]
pub struct AnimateTextParams {
    /// Text layers: each gets a new animator (with a Range Selector) holding the
    /// property. Ignored when `animator` is given.
    #[serde(default)]
    pub layers: Vec<PrimPath>,
    /// Add the property to this animator instead (the animator's Add menu).
    #[serde(default)]
    pub animator: Option<PrimPath>,
    /// `font_axes`: the variable font axes (OpenType tags such as `wght`) to
    /// animate (Animate Text > Variable Font Axes).
    #[serde(default)]
    pub axes: Vec<String>,
    /// anchor_point, position, scale, skew, rotation, opacity, all_transform,
    /// fill_rgb / fill_hue / fill_saturation / fill_brightness / fill_opacity,
    /// the same for stroke_, stroke_width, tracking, line_spacing or blur.
    pub property: String,
}

impl Command for AnimateText {
    type Params = AnimateTextParams;
    type Output = AnimatorsOutput;
    const ID: &'static str = "text.animate";
    const TITLE: &'static str = "Animate Text";
    const DESCRIPTION: &'static str = "Animate a text property: a new animator with a Range Selector on each text layer (AE Animation > Animate Text), or the property added to an existing animator (its Add menu).";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<AnimatorsOutput, CommandError> {
        let props: Vec<(String, Value)> = if p.property == "font_axes" {
            if p.axes.is_empty() {
                return Err(fail("no font axes to animate"));
            }
            let mut out = Vec::new();
            for tag in &p.axes {
                if tag.len() != 4 || !tag.is_ascii() {
                    return Err(fail(format!("`{tag}` is not a font axis tag")));
                }
                out.push((format!("{TEXT_AXIS_PREFIX}{tag}"), Value::Float(0.0)));
            }
            out
        } else {
            animator_properties(&p.property)
                .ok_or_else(|| fail(format!("unknown text animator property `{}`", p.property)))?
                .into_iter()
                .map(|(a, v)| (a.to_owned(), v))
                .collect()
        };
        // AE animates at most 8 font axes per text layer.
        let layers: Vec<PrimPath> = match &p.animator {
            Some(a) => query::owning_layer(tx.stage(), a).into_iter().collect(),
            None => p.layers.clone(),
        };
        for layer in &layers {
            let mut tags: Vec<String> = animators_of(tx.stage(), layer)
                .iter()
                .filter_map(|a| tx.stage().prim(a))
                .flat_map(|v| {
                    v.attr_names()
                        .into_iter()
                        .filter_map(|n| n.strip_prefix(TEXT_AXIS_PREFIX).map(str::to_owned))
                        .collect::<Vec<_>>()
                })
                .collect();
            tags.extend(p.axes.iter().cloned());
            tags.cold_sort();
            tags.dedup();
            if tags.len() > 8 {
                return Err(fail(
                    "This text layer has reached the maximum supported number of animated variable font axes (8).",
                ));
            }
        }
        let animators = match p.animator {
            Some(a) => vec![a],
            None => {
                let mut out = Vec::new();
                for layer in &p.layers {
                    crate::util::ensure_unlocked(tx.stage(), [layer])?;
                    let n = animators_of(tx.stage(), layer).len() + 1;
                    let folder = crate::util::child(layer, ANIMATORS)?;
                    let name =
                        query::unique_child_name(tx.stage(), &folder, &format!("animator_{n}"));
                    let created = CreateTextAnimator.run(
                        tx,
                        CreateTextAnimatorParams {
                            layer: layer.clone(),
                            name,
                        },
                    )?;
                    out.push(created.path);
                }
                out
            }
        };
        for a in &animators {
            crate::util::ensure_unlocked(tx.stage(), [a])?;
            // Per-character 3D: Rotation comes as X, Y and Z Rotation (AE).
            let mut props = props.clone();
            if let Some(at) = props
                .iter()
                .position(|(attr, _)| attr == "animator:rotation")
                && query::owning_layer(tx.stage(), a)
                    .is_some_and(|l| crate::text_outlines::per_character_3d(tx.stage(), &l))
            {
                props.insert(at, ("animator:rotation_y".into(), Value::Float(0.0)));
                props.insert(at, ("animator:rotation_x".into(), Value::Float(0.0)));
            }
            for (attr, value) in &props {
                // The animator's Add menu keeps a property it already has.
                if crate::query::attr_spec(tx.stage(), a, attr).is_none() {
                    set(tx, a, attr, value.clone())?;
                }
            }
        }
        Ok(AnimatorsOutput { animators })
    }
}

// ---------------------------------------------------------------------------

pub struct AddTextSelector;

#[derive(Deserialize, JsonSchema)]
pub struct AddTextSelectorParams {
    pub animator: PrimPath,
    /// `range`, `wiggly` or `expression`.
    #[serde(default = "range")]
    pub selector: String,
}

/// AE's Amount expression of a new Expression Selector.
pub const EXPRESSION_SELECTOR_DEFAULT: &str = "selectorValue * textIndex/textTotal";

/// The selector type of a selector prim (`range` when not set).
pub fn selector_kind(stage: &bae_model::Stage, selector: &PrimPath) -> String {
    stage
        .prim(selector)
        .and_then(|v| query::static_value(&v, "selector_type"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "range".into())
}

fn range() -> String {
    "range".into()
}

impl Command for AddTextSelector {
    type Params = AddTextSelectorParams;
    type Output = PathOutput;
    const ID: &'static str = "text.add_selector";
    const TITLE: &'static str = "Add Text Selector";
    const DESCRIPTION: &'static str = "Add a selector to a text animator (AE Animation > Add Text Selector, the animator's Add > Selector menu).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<Self::Output, CommandError> {
        let kind = p.selector.as_str();
        if !matches!(kind, "range" | "wiggly" | "expression") {
            return Err(fail(format!("unknown selector `{kind}`")));
        }
        crate::util::ensure_unlocked(tx.stage(), [&p.animator])?;
        let n = selectors_of(tx.stage(), &p.animator)
            .iter()
            .filter(|s| selector_kind(tx.stage(), s) == kind)
            .count()
            + 1;
        let name = query::unique_child_name(tx.stage(), &p.animator, &format!("{kind}_{n}"));
        let path = crate::util::child(&p.animator, &name)?;
        CreatePrim.run(
            tx,
            CreatePrimParams {
                path: path.clone(),
                prim_type: PrimType::TEXT_SELECTOR,
                index: None,
            },
        )?;
        if kind != "range" {
            set(tx, &path, "selector_type", Value::Enum(kind.into()))?;
        }
        // AE: Wiggly Selectors start in Intersect mode; the Expression
        // Selector has no Mode, and its Amount has AE's default expression.
        if kind == "wiggly" {
            set(tx, &path, "mode", Value::Enum("intersect".into()))?;
        }
        if kind == "expression" {
            bae_model::commands::SetExpression.run(
                tx,
                bae_model::commands::SetExpressionParams {
                    path: path.clone(),
                    attr: "expression_amount".into(),
                    source: Some(EXPRESSION_SELECTOR_DEFAULT.into()),
                    enabled: true,
                },
            )?;
        }
        Ok(PathOutput { path })
    }
}

// ---------------------------------------------------------------------------

pub struct RemoveTextAnimators;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveTextAnimatorsParams {
    pub layers: Vec<PrimPath>,
}

impl Command for RemoveTextAnimators {
    type Params = RemoveTextAnimatorsParams;
    type Output = ();
    const ID: &'static str = "text.remove_animators";
    const TITLE: &'static str = "Remove All Text Animators";
    const DESCRIPTION: &'static str =
        "Remove every animator of text layers (AE Animation > Remove All Text Animators).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        crate::util::ensure_unlocked(tx.stage(), p.layers.iter())?;
        let all: Vec<PrimPath> = p
            .layers
            .iter()
            .flat_map(|l| animators_of(tx.stage(), l))
            .collect();
        let comps = crate::essential::comps_around(tx.stage(), &all);
        crate::layer::delete_prims(tx, &all, bae_model::Time::ZERO)?;
        crate::essential::forget_deleted(tx, &comps)
    }
}

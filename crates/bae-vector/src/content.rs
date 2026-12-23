//! Shape layer contents as a typed tree (AE-SHP-001/002): groups, paths, paints
//! and path operators, in Timeline order (index 0 = top).
//!
//! Built from bae-anim's evaluated prims ([`ShapeGroup::from_evaluated`]) or
//! directly in code (Ai import, design workspace). [`crate::scene`] turns the
//! tree into a draw list following AE's order of operations.

use std::sync::Arc;

use bae_anim::EvaluatedPrim;
use bae_model::{BezierPath, PrimPath, PrimType, Value};
use kurbo::{Affine, BezPath};

use crate::operators::{Noise, Offset, Repeater, Wiggle, WiggleTransform};
use crate::paint::{
    BlendMode, Brush, Composite, FillRule, Gradient, GradientKind, LineCap, LineJoin, Paint,
    PaintKind, StrokeStyle, paint_color,
};
use crate::path::{point, reversed, to_bez_path};
use crate::primitive::{Direction, EllipseShape, RectShape, StarShape, StarType};
use crate::variable_stroke::{Taper, Wave, WaveLength, WidthProfile};

/// A group transform (AE-SHP-029). Units as in AE: pixels, percent, degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupTransform {
    pub anchor_point: [f64; 2],
    pub position: [f64; 2],
    /// Percent.
    pub scale: [f64; 2],
    /// Degrees.
    pub skew: f64,
    /// Degrees.
    pub skew_axis: f64,
    /// Degrees, clockwise.
    pub rotation: f64,
    /// Percent.
    pub opacity: f64,
}

impl Default for GroupTransform {
    fn default() -> Self {
        Self {
            anchor_point: [0.0; 2],
            position: [0.0; 2],
            scale: [100.0; 2],
            skew: 0.0,
            skew_axis: 0.0,
            rotation: 0.0,
            opacity: 100.0,
        }
    }
}

impl GroupTransform {
    /// Group space → parent space:
    /// `T(position) · R(rotation) · K(skew, axis) · S(scale) · T(−anchor)`, with
    /// `K = R(−axis) · shear(tan(−skew)) · R(axis)` (lottie-web's order).
    pub fn matrix(&self) -> Affine {
        let skew = if self.skew == 0.0 {
            Affine::IDENTITY
        } else {
            let axis = self.skew_axis.to_radians();
            let shear = Affine::new([1.0, 0.0, (-self.skew.to_radians()).tan(), 1.0, 0.0, 0.0]);
            Affine::rotate(-axis) * shear * Affine::rotate(axis)
        };
        Affine::translate((self.position[0], self.position[1]))
            * Affine::rotate(self.rotation.to_radians())
            * skew
            * Affine::scale_non_uniform(self.scale[0] / 100.0, self.scale[1] / 100.0)
            * Affine::translate((-self.anchor_point[0], -self.anchor_point[1]))
    }
}

/// Where a path item's geometry comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum PathSource {
    Rect(RectShape),
    Ellipse(EllipseShape),
    Star(StarShape),
    /// Freeform path (AE "Path", AE-SHP-013).
    Bezier(Arc<BezierPath>),
}

/// A path item: generates geometry, invisible on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct PathItem {
    pub source: PathSource,
    pub direction: Direction,
}

impl PathItem {
    /// The generated path in AE vertex form, direction applied.
    pub fn to_bezier(&self) -> BezierPath {
        match &self.source {
            PathSource::Rect(r) => r.to_path(self.direction),
            PathSource::Ellipse(e) => e.to_path(self.direction),
            PathSource::Star(s) => s.to_path(self.direction),
            PathSource::Bezier(b) => match self.direction {
                Direction::Normal => BezierPath::clone(b),
                Direction::Reversed => reversed(b),
            },
        }
    }

    /// The generated path as a kurbo path in group space.
    pub fn to_bez_path(&self) -> BezPath {
        match (&self.source, self.direction) {
            (PathSource::Bezier(b), Direction::Normal) => to_bez_path(b),
            _ => to_bez_path(&self.to_bezier()),
        }
    }
}

/// Trim Paths "Trim Multiple Shapes" (AE-SHP-036).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrimMode {
    /// Every shape is trimmed with the same range of its own length.
    #[default]
    Simultaneously,
    /// All shapes are trimmed as one sequence in Timeline order.
    Individually,
}

/// Trim Paths parameters (AE-SHP-036).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrimPaths {
    /// Percent, clamped to 0–100.
    pub start: f64,
    /// Percent, clamped to 0–100.
    pub end: f64,
    /// Degrees; 360° = one full length.
    pub offset: f64,
    pub mode: TrimMode,
}

impl Default for TrimPaths {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 100.0,
            offset: 0.0,
            mode: TrimMode::Simultaneously,
        }
    }
}

/// Merge Paths mode (AE-SHP-031).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MergeMode {
    /// Combine into one compound path (the paint's fill rule decides holes).
    #[default]
    Merge,
    Add,
    Subtract,
    Intersect,
    Exclude,
}

impl MergeMode {
    /// From the project token.
    pub fn from_token(token: &str) -> Self {
        match token {
            "add" => MergeMode::Add,
            "subtract" => MergeMode::Subtract,
            "intersect" => MergeMode::Intersect,
            "exclude" => MergeMode::Exclude,
            _ => MergeMode::Merge,
        }
    }
}

/// A path operator: modifies the paths above it in its group.
#[derive(Clone, Debug, PartialEq)]
pub enum Operator {
    Trim(TrimPaths),
    Merge(MergeMode),
    Offset(Offset),
    Pucker(f64),
    Repeater(Repeater),
    Round(f64),
    Twist {
        angle: f64,
        center: [f64; 2],
    },
    Wiggle(Wiggle),
    WiggleTransform(WiggleTransform),
    Zigzag {
        size: f64,
        detail: f64,
        smooth: bool,
    },
    /// An operator that is not implemented yet (token from the `operator`
    /// attribute); it passes geometry through unchanged.
    Unsupported(String),
}

/// One item of a group's contents.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeItem {
    Group(ShapeGroup),
    Path(PathItem),
    Paint(Paint),
    Operator(Operator),
}

/// A group (or the root Contents of a shape layer, with identity transform).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeGroup {
    /// The prim this group came from (`None` for the root and for code-built trees).
    pub path: Option<PrimPath>,
    pub transform: GroupTransform,
    pub blend: BlendMode,
    /// Timeline order: index 0 is the top item.
    pub items: Vec<ShapeItem>,
    /// Each item's place, counting those that are turned off; what wiggles
    /// goes by it. Empty when there are none.
    pub places: Vec<usize>,
}

impl ShapeGroup {
    /// An empty group with identity transform.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends an item (builder style).
    #[must_use]
    pub fn with(mut self, item: ShapeItem) -> Self {
        self.items.push(item);
        self
    }

    /// [`Self::places`] of the item at `i`.
    pub(crate) fn place(&self, i: usize) -> usize {
        self.places.get(i).copied().unwrap_or(i)
    }

    /// The root group of a shape layer from bae-anim's evaluated contents
    /// ([`bae_anim::EvaluatedLayer::contents`]). Unknown prims and disabled items
    /// (`enabled = false`) are skipped; problems are appended to `warnings`.
    pub fn from_evaluated(contents: &[EvaluatedPrim], warnings: &mut Vec<String>) -> Self {
        let mut root = ShapeGroup::new();
        parse_items(contents, &mut root, warnings, &mut Vec::new());
        root
    }
}

const MAX_DEPTH: usize = 64;

/// `groups`: the way here, each group by its place among its parent's items.
fn parse_items(
    prims: &[EvaluatedPrim],
    out: &mut ShapeGroup,
    warnings: &mut Vec<String>,
    groups: &mut Vec<usize>,
) {
    if groups.len() > MAX_DEPTH {
        warnings.push("shape groups nested too deeply".to_owned());
        return;
    }
    for (index, prim) in prims.iter().enumerate() {
        if prim.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let a = Attrs(prim);
        let Some(ty) = &prim.prim_type else {
            // Untyped prims are folders of items (e.g. a group's `contents`).
            parse_items(&prim.children, out, warnings, groups);
            continue;
        };
        let item = if *ty == PrimType::FOLDER {
            parse_items(&prim.children, out, warnings, groups);
            continue;
        } else if *ty == PrimType::SHAPE_GROUP {
            let mut group = ShapeGroup {
                path: Some(prim.path.clone()),
                transform: GroupTransform {
                    anchor_point: a.vec2("transform:anchor_point", [0.0; 2]),
                    position: a.vec2("transform:position", [0.0; 2]),
                    scale: a.vec2("transform:scale", [100.0; 2]),
                    skew: a.f64("transform:skew", 0.0),
                    skew_axis: a.f64("transform:skew_axis", 0.0),
                    rotation: a.f64("transform:rotation", 0.0),
                    opacity: a.f64("transform:opacity", 100.0),
                },
                blend: a.blend(warnings),
                ..Default::default()
            };
            groups.push(index);
            parse_items(&prim.children, &mut group, warnings, groups);
            groups.pop();
            ShapeItem::Group(group)
        } else if *ty == PrimType::PATH {
            let source = match prim.get("path") {
                Some(Value::Bezier(b)) => b.clone(),
                _ => Arc::default(),
            };
            path_item(&a, PathSource::Bezier(source))
        } else if *ty == PrimType::RECT {
            path_item(
                &a,
                PathSource::Rect(RectShape {
                    size: a.vec2("size", [100.0; 2]),
                    position: a.vec2("position", [0.0; 2]),
                    roundness: a.f64("roundness", 0.0),
                }),
            )
        } else if *ty == PrimType::ELLIPSE {
            path_item(
                &a,
                PathSource::Ellipse(EllipseShape {
                    size: a.vec2("size", [100.0; 2]),
                    position: a.vec2("position", [0.0; 2]),
                }),
            )
        } else if *ty == PrimType::STAR {
            path_item(
                &a,
                PathSource::Star(StarShape {
                    star_type: match a.token("star_type").as_deref() {
                        Some("polygon") => StarType::Polygon,
                        _ => StarType::Star,
                    },
                    points: a.f64("points", 5.0),
                    position: a.vec2("position", [0.0; 2]),
                    rotation: a.f64("rotation", 0.0),
                    inner_radius: a.f64("inner_radius", 50.0),
                    outer_radius: a.f64("outer_radius", 100.0),
                    inner_roundness: a.f64("inner_roundness", 0.0),
                    outer_roundness: a.f64("outer_roundness", 0.0),
                }),
            )
        } else if *ty == PrimType::FILL {
            ShapeItem::Paint(Paint {
                kind: PaintKind::Fill(a.fill_rule()),
                brush: Brush::Solid(paint_color(a.color("color", [1.0, 0.0, 0.0, 1.0]))),
                opacity: a.opacity(),
                blend: a.blend(warnings),
                composite: a.composite(),
            })
        } else if *ty == PrimType::STROKE {
            ShapeItem::Paint(Paint {
                kind: PaintKind::Stroke(a.stroke_style()),
                brush: Brush::Solid(paint_color(a.color("color", [1.0; 4]))),
                opacity: a.opacity(),
                blend: a.blend(warnings),
                composite: a.composite(),
            })
        } else if *ty == PrimType::GRADIENT_FILL {
            ShapeItem::Paint(Paint {
                kind: PaintKind::Fill(a.fill_rule()),
                brush: Brush::Gradient(a.gradient()),
                opacity: a.opacity(),
                blend: a.blend(warnings),
                composite: a.composite(),
            })
        } else if *ty == PrimType::GRADIENT_STROKE {
            ShapeItem::Paint(Paint {
                kind: PaintKind::Stroke(a.stroke_style()),
                brush: Brush::Gradient(a.gradient()),
                opacity: a.opacity(),
                blend: a.blend(warnings),
                composite: a.composite(),
            })
        } else if *ty == PrimType::SHAPE_OPERATOR {
            ShapeItem::Operator(parse_operator(&a, warnings, groups, index))
        } else {
            warnings.push(format!(
                "{}: `{}` is not a shape item",
                prim.path,
                ty.as_str()
            ));
            continue;
        };
        out.places.push(index);
        out.items.push(item);
    }
}

fn parse_operator(
    a: &Attrs<'_>,
    warnings: &mut Vec<String>,
    groups: &[usize],
    index: usize,
) -> Operator {
    let token = a
        .token("match_name")
        .or_else(|| a.token("operator"))
        .unwrap_or_else(|| "trim".into());
    let param = |name| crate::operators::parameter_attr(name);
    let number = |name, legacy, default| a.f64(&param(name), a.f64(legacy, default));
    let vector = |name, legacy, default| a.vec2(&param(name), a.vec2(legacy, default));
    // What Wiggle Paths and Wiggle Transform share.
    let noise = |frequency, operator: &str| {
        let number = |name, own: &str, default| {
            let own = format!("{operator}:{own}");
            a.f64(&param(name), a.f64(&own, default))
        };
        Noise {
            frequency: number(frequency, "frequency", 2.0),
            correlation: number("ADBE Vector Correlation", "correlation", 50.0),
            temporal_phase: number("ADBE Vector Temporal Phase", "temporal_phase", 0.0),
            spatial_phase: number("ADBE Vector Spatial Phase", "spatial_phase", 0.0),
            seed: number("ADBE Vector Random Seed", "seed", 0.0),
            groups: groups.into(),
            index,
        }
    };
    match token.as_str() {
        "ADBE Vector Filter - Trim" | "trim" => Operator::Trim(TrimPaths {
            start: a.f64("trim:start", 0.0),
            end: a.f64("trim:end", 100.0),
            offset: a.f64("trim:offset", 0.0),
            mode: match a.token("trim:mode").as_deref() {
                Some("individually") => TrimMode::Individually,
                _ => TrimMode::Simultaneously,
            },
        }),
        "ADBE Vector Filter - Merge" | "merge" => {
            let mode = match a.0.f64(&param("ADBE Vector Merge Type")).map(|v| v as i32) {
                Some(2) => MergeMode::Add,
                Some(3) => MergeMode::Subtract,
                Some(4) => MergeMode::Intersect,
                Some(5) => MergeMode::Exclude,
                Some(_) => MergeMode::Merge,
                None => MergeMode::from_token(a.token("merge:mode").as_deref().unwrap_or("merge")),
            };
            Operator::Merge(mode)
        }
        "ADBE Vector Filter - Offset" | "offset" => Operator::Offset(Offset {
            amount: number("ADBE Vector Offset Amount", "offset:amount", 10.0),
            join: match number("ADBE Vector Offset Line Join", "offset:line_join", 1.0) as i32 {
                2 => kurbo::Join::Round,
                3 => kurbo::Join::Bevel,
                _ => kurbo::Join::Miter,
            },
            miter_limit: number("ADBE Vector Offset Miter Limit", "offset:miter_limit", 4.0),
            copies: number("ADBE Vector Offset Copies", "offset:copies", 1.0),
            copy_offset: number("ADBE Vector Offset Copy Offset", "offset:copy_offset", 1.0),
        }),
        "ADBE Vector Filter - PB" | "pucker_bloat" => Operator::Pucker(number(
            "ADBE Vector PuckerBloat Amount",
            "pucker_bloat:amount",
            10.0,
        )),
        "ADBE Vector Filter - RC" | "round_corners" => Operator::Round(number(
            "ADBE Vector RoundCorner Radius",
            "round_corners:radius",
            10.0,
        )),
        "ADBE Vector Filter - Twist" | "twist" => Operator::Twist {
            angle: number("ADBE Vector Twist Angle", "twist:angle", 10.0),
            center: vector("ADBE Vector Twist Center", "twist:center", [0.0; 2]),
        },
        "ADBE Vector Filter - Repeater" | "repeater" => Operator::Repeater(Repeater {
            copies: number("ADBE Vector Repeater Copies", "repeater:copies", 1.0),
            offset: number("ADBE Vector Repeater Offset", "repeater:offset", 0.0),
            order: match a.0.f64(&param("ADBE Vector Repeater Order")) {
                Some(1.0) => Composite::Below,
                Some(_) => Composite::Above,
                None => Composite::from_token(
                    a.token("repeater:composite").as_deref().unwrap_or("below"),
                ),
            },
            anchor: vector(
                "ADBE Vector Repeater Anchor",
                "repeater:anchor_point",
                [0.0; 2],
            ),
            position: vector(
                "ADBE Vector Repeater Position",
                "repeater:position",
                [0.0; 2],
            ),
            scale: vector("ADBE Vector Repeater Scale", "repeater:scale", [100.0; 2]),
            rotation: number("ADBE Vector Repeater Rotation", "repeater:rotation", 0.0),
            start_opacity: number(
                "ADBE Vector Repeater Opacity 1",
                "repeater:start_opacity",
                100.0,
            ),
            end_opacity: number(
                "ADBE Vector Repeater Opacity 2",
                "repeater:end_opacity",
                100.0,
            ),
        }),
        "ADBE Vector Filter - Roughen" | "roughen" | "wiggle_paths" => Operator::Wiggle(Wiggle {
            size: number("ADBE Vector Roughen Size", "wiggle_paths:size", 10.0),
            detail: number("ADBE Vector Roughen Detail", "wiggle_paths:detail", 10.0),
            smooth: number("ADBE Vector Roughen Points", "wiggle_paths:points", 1.0) == 2.0,
            noise: noise("ADBE Vector Temporal Freq", "wiggle_paths"),
        }),
        "ADBE Vector Filter - Wiggler" | "wiggle_transform" => {
            Operator::WiggleTransform(WiggleTransform {
                anchor: vector(
                    "ADBE Vector Wiggler Anchor",
                    "wiggle_transform:anchor_point",
                    [0.0; 2],
                ),
                position: vector(
                    "ADBE Vector Wiggler Position",
                    "wiggle_transform:position",
                    [0.0; 2],
                ),
                scale: vector(
                    "ADBE Vector Wiggler Scale",
                    "wiggle_transform:scale",
                    [0.0; 2],
                ),
                rotation: number(
                    "ADBE Vector Wiggler Rotation",
                    "wiggle_transform:rotation",
                    0.0,
                ),
                noise: noise("ADBE Vector Xform Temporal Freq", "wiggle_transform"),
            })
        }
        "ADBE Vector Filter - Zigzag" | "zig_zag" => Operator::Zigzag {
            size: number("ADBE Vector Zigzag Size", "zig_zag:size", 5.0),
            detail: number("ADBE Vector Zigzag Detail", "zig_zag:detail", 10.0),
            smooth: number("ADBE Vector Zigzag Points", "zig_zag:points", 1.0) == 2.0,
        },
        other => {
            warnings.push(format!(
                "{}: shape operator `{other}` is not implemented yet",
                a.0.path
            ));
            Operator::Unsupported(other.to_owned())
        }
    }
}

fn path_item(a: &Attrs<'_>, source: PathSource) -> ShapeItem {
    ShapeItem::Path(PathItem {
        source,
        direction: Direction::from_token(a.token("direction").as_deref().unwrap_or("normal")),
    })
}

/// Typed attribute access with schema defaults.
struct Attrs<'a>(&'a EvaluatedPrim);

impl Attrs<'_> {
    fn f64(&self, name: &str, default: f64) -> f64 {
        self.0
            .f64(name)
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }

    fn vec2(&self, name: &str, default: [f64; 2]) -> [f64; 2] {
        match self.0.get(name) {
            Some(Value::Vec2(v)) => *v,
            Some(Value::Vec3(v)) => [v[0], v[1]],
            Some(Value::Float(v)) => [*v, *v],
            _ => default,
        }
    }

    fn color(&self, name: &str, default: [f64; 4]) -> [f64; 4] {
        match self.0.get(name) {
            Some(Value::Color(c)) => *c,
            Some(Value::Vec3(c)) => [c[0], c[1], c[2], 1.0],
            _ => default,
        }
    }

    fn token(&self, name: &str) -> Option<String> {
        self.0.get(name).and_then(Value::as_str).map(str::to_owned)
    }

    fn opacity(&self) -> f64 {
        (self.f64("opacity", 100.0) / 100.0).clamp(0.0, 1.0)
    }

    fn fill_rule(&self) -> FillRule {
        FillRule::from_token(self.token("fill_rule").as_deref().unwrap_or("non_zero"))
    }

    fn composite(&self) -> Composite {
        Composite::from_token(self.token("composite").as_deref().unwrap_or("below"))
    }

    fn blend(&self, warnings: &mut Vec<String>) -> BlendMode {
        match self.token("blend_mode") {
            None => BlendMode::Normal,
            Some(t) => BlendMode::from_token(&t).unwrap_or_else(|| {
                warnings.push(format!(
                    "{}: blend mode `{t}` is not supported inside shape layers yet, using normal",
                    self.0.path
                ));
                BlendMode::Normal
            }),
        }
    }

    fn stroke_style(&self) -> StrokeStyle {
        // The dashes and gaps added, in AE's order; else a longer pattern.
        let added: Vec<f64> = ["dash_1", "gap_1", "dash_2", "gap_2", "dash_3", "gap_3"]
            .iter()
            .filter_map(|a| self.0.f64(a))
            .collect();
        let dashes = match self.0.get("dashes") {
            _ if !added.is_empty() => added,
            Some(Value::FloatList(l)) => l.clone(),
            _ => Vec::new(),
        };
        let pixels = self.token("taper:units").as_deref() == Some("pixels");
        let length = |percent: &str, px: &str| self.f64(if pixels { px } else { percent }, 0.0);
        let profile = WidthProfile {
            taper: Taper {
                pixels,
                start_length: length("taper:start_length", "taper:start_length_px"),
                end_length: length("taper:end_length", "taper:end_length_px"),
                start_width: self.f64("taper:start_width", 0.0),
                end_width: self.f64("taper:end_width", 0.0),
                start_ease: self.f64("taper:start_ease", 0.0),
                end_ease: self.f64("taper:end_ease", 0.0),
            },
            wave: Wave {
                amount: self.f64("wave:amount", 0.0),
                length: if self.token("wave:units").as_deref() == Some("cycles") {
                    WaveLength::Cycles(self.f64("wave:cycles", 10.0))
                } else {
                    WaveLength::Pixels(self.f64("wave:wavelength", 100.0))
                },
                phase: self.f64("wave:phase", 0.0),
            },
        };
        StrokeStyle {
            width: self.f64("width", 2.0),
            cap: LineCap::from_token(self.token("line_cap").as_deref().unwrap_or("butt")),
            join: LineJoin::from_token(self.token("line_join").as_deref().unwrap_or("miter")),
            miter_limit: self.f64("miter_limit", 4.0),
            dashes,
            dash_offset: self.f64("dash_offset", 0.0),
            profile,
        }
    }

    fn gradient(&self) -> Gradient {
        let colors = match self.0.get("colors") {
            Some(Value::FloatList(l)) => l.as_slice(),
            _ => &[],
        };
        let color_stops = self.f64("color_stops", 2.0).max(0.0) as usize;
        let opacity_stops = self.f64("opacity_stops", 0.0).max(0.0) as usize;
        let kind = match self.token("gradient_type").as_deref() {
            Some("radial") => GradientKind::Radial {
                highlight_length: self.f64("highlight_length", 0.0),
                highlight_angle: self.f64("highlight_angle", 0.0),
            },
            _ => GradientKind::Linear,
        };
        Gradient {
            kind,
            start: point(self.vec2("start_point", [0.0, 0.0])),
            end: point(self.vec2("end_point", [100.0, 0.0])),
            stops: Gradient::stops_from_colors(&bae_model::gradient::GradientColors::parse(
                colors,
                color_stops,
                opacity_stops,
            )),
            transform: {
                let [x, y] = self.vec2("gradient_scale", [100.0, 100.0]);
                Affine::rotate(self.f64("gradient_rotation", 0.0).to_radians())
                    * Affine::scale_non_uniform(x / 100.0, y / 100.0)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use kurbo::Point;

    use super::*;

    fn prim(path: &str, ty: PrimType, attrs: &[(&str, Value)]) -> EvaluatedPrim {
        EvaluatedPrim {
            path: PrimPath::new(path).unwrap(),
            prim_type: Some(ty),
            attrs: attrs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            children: Vec::new().into(),
        }
    }

    #[test]
    fn group_matrix_follows_ae_order() {
        let t = GroupTransform {
            anchor_point: [10.0, 0.0],
            position: [100.0, 50.0],
            scale: [200.0, 100.0],
            rotation: 90.0,
            ..GroupTransform::default()
        };
        // Anchor → origin, scale x2 in x, rotate 90° clockwise (y down), move.
        let p = t.matrix() * Point::new(20.0, 0.0);
        assert!(
            (p.x - 100.0).abs() < 1e-9 && (p.y - 70.0).abs() < 1e-9,
            "{p:?}"
        );
        // Positive skew with axis 0 shears the top to the right (y up = negative).
        let s = GroupTransform {
            skew: 45.0,
            ..GroupTransform::default()
        };
        let q = s.matrix() * Point::new(0.0, -10.0);
        assert!((q.x - 10.0).abs() < 1e-9, "{q:?}");
    }

    /// Where AE 26.2.1 draws the dashes of a line from x 20 to 280 (its
    /// butt caps, read off its renders): the pattern starts at the path's
    /// start, a positive Offset moves it back, an odd one repeats.
    #[test]
    fn dashes_fall_where_after_effects_draws_them() {
        let line = {
            let mut p = BezPath::new();
            p.move_to((20.0, 50.0));
            p.line_to((280.0, 50.0));
            p
        };
        let f = Value::Float;
        for (attrs, want) in [
            (
                vec![("dash_1", f(40.0)), ("gap_1", f(20.0))],
                vec![(20, 60), (80, 120), (140, 180), (200, 240), (260, 280)],
            ),
            (
                vec![
                    ("dash_1", f(40.0)),
                    ("gap_1", f(20.0)),
                    ("dash_offset", f(10.0)),
                ],
                vec![(20, 50), (70, 110), (130, 170), (190, 230), (250, 280)],
            ),
            (
                vec![
                    ("dash_1", f(40.0)),
                    ("gap_1", f(20.0)),
                    ("dash_offset", f(-25.0)),
                ],
                vec![(20, 25), (45, 85), (105, 145), (165, 205), (225, 265)],
            ),
            (
                vec![("dash_1", f(40.0))],
                vec![(20, 60), (100, 140), (180, 220), (260, 280)],
            ),
            (
                vec![("dash_1", f(40.0)), ("gap_1", f(10.0)), ("dash_2", f(5.0))],
                vec![
                    (20, 60),
                    (70, 75),
                    (115, 125),
                    (130, 170),
                    (180, 185),
                    (225, 235),
                    (240, 280),
                ],
            ),
            // An older project's pattern, kept as one list.
            (
                vec![("dashes", Value::FloatList(vec![40.0, 20.0]))],
                vec![(20, 60), (80, 120), (140, 180), (200, 240), (260, 280)],
            ),
        ] {
            let stroke = prim("/c/l/contents/s", PrimType::STROKE, &attrs);
            let root = ShapeGroup::from_evaluated(&[stroke], &mut Vec::new());
            let ShapeItem::Paint(Paint {
                kind: PaintKind::Stroke(style),
                ..
            }) = &root.items[0]
            else {
                panic!("expected a stroke")
            };
            let mut drawn: Vec<(i32, i32)> = Vec::new();
            let pattern = style.effective_dashes();
            for el in kurbo::dash(line.iter(), style.dash_offset, &pattern) {
                match el {
                    kurbo::PathEl::MoveTo(p) => drawn.push((p.x.round() as i32, 0)),
                    kurbo::PathEl::LineTo(p) => {
                        drawn.last_mut().unwrap().1 = p.x.round() as i32;
                    }
                    _ => {}
                }
            }
            drawn.retain(|(a, b)| a != b);
            drawn.sort();
            drawn.dedup();
            // Pieces of one dash drawn end to end.
            let mut joined: Vec<(i32, i32)> = Vec::new();
            for (a, b) in drawn {
                match joined.last_mut() {
                    Some(last) if last.1 == a => last.1 = b,
                    _ => joined.push((a, b)),
                }
            }
            assert_eq!(joined, want, "{attrs:?}");
        }
    }

    #[test]
    fn parses_evaluated_contents() {
        let mut group = prim(
            "/c/l/contents/g",
            PrimType::SHAPE_GROUP,
            &[("transform:position", Value::Vec2([5.0, 6.0]))],
        );
        let mut folder = prim("/c/l/contents/g/contents", PrimType::FOLDER, &[]);
        folder.children = vec![
            prim(
                "/c/l/contents/g/contents/rect",
                PrimType::RECT,
                &[("size", Value::Vec2([20.0, 10.0]))],
            ),
            prim(
                "/c/l/contents/g/contents/fill",
                PrimType::FILL,
                &[
                    ("color", Value::Color([0.0, 1.0, 0.0, 1.0])),
                    ("opacity", Value::Float(50.0)),
                    ("fill_rule", Value::Enum("even_odd".into())),
                ],
            ),
            prim(
                "/c/l/contents/g/contents/hidden",
                PrimType::STROKE,
                &[("enabled", Value::Bool(false))],
            ),
            prim(
                "/c/l/contents/g/contents/wiggle",
                PrimType::SHAPE_OPERATOR,
                &[("operator", Value::Enum("wiggle_paths".into()))],
            ),
        ]
        .into();
        group.children = vec![folder].into();
        let mut warnings = Vec::new();
        let root = ShapeGroup::from_evaluated(&[group], &mut warnings);
        let ShapeItem::Group(g) = &root.items[0] else {
            panic!("expected a group")
        };
        assert_eq!(g.transform.position, [5.0, 6.0]);
        assert_eq!(g.items.len(), 3, "disabled stroke skipped");
        assert!(matches!(
            &g.items[0],
            ShapeItem::Path(PathItem {
                source: PathSource::Rect(r),
                ..
            }) if r.size == [20.0, 10.0]
        ));
        let ShapeItem::Paint(fill) = &g.items[1] else {
            panic!("expected a paint")
        };
        assert_eq!(fill.opacity, 0.5);
        assert_eq!(fill.kind, PaintKind::Fill(FillRule::EvenOdd));
        assert_eq!(fill.brush, Brush::Solid([0.0, 1.0, 0.0, 1.0]));
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

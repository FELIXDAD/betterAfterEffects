//! Paint strokes (AE: Brush, Clone Stamp and Eraser in the Layer panel): the
//! `ADBE Paint Group` of a Paint effect, read and written alike. A stroke is
//! `tdmn` "ADBE Paint Atom", its kind (`pnta`), then a group with its blend
//! mode, when it shows (`ADBE Paint Duration`: start and length, layer time),
//! its path, options and transform. AE lists the topmost stroke first and
//! leaves out what is at its default. The path is a mask's, a fraction of the
//! layer's size, with how it was drawn after it (`pnts`): when the brush
//! passed each vertex (`tmds`) and the pen's say on size, opacity, flow, angle
//! and roundness (`dmtr` … `rndn`, over the time drawing took). Measured with
//! AE 26.2.1 (2026-12-22, `tests/aep/build_t45.jsx`).

use super::*;

pub(super) const EFFECT: &str = "ADBE Paint";
/// The effect's strokes.
pub(super) const GROUP: &str = "ADBE Paint Group";
pub(super) const ATOM: &str = "ADBE Paint Atom";
/// The effect's own parameters: their names carry no number.
pub(super) const PARAMS: [(&str, i32); 1] = [("ADBE Paint On Transparent", 1)];
pub(super) const DURATION: &str = "ADBE Paint Duration";
pub(super) const SHAPE: &str = "ADBE Paint Shape";
const OPTIONS: &str = "ADBE Paint Properties";
const TRANSFORM_GROUP: &str = "ADBE Paint Transform";

/// A stroke's kind (`pnta`): AE draws 0 and 1 alike, as the Brush; 3 brings
/// back the layer under the paint.
pub(super) const BRUSH: u32 = 1;
pub(super) const CLONE: u32 = 2;
pub(super) const ERASER: u32 = 3;
/// The blend mode that takes the layer away where the stroke is white: an
/// Eraser of Layer Source & Paint.
pub(super) const ERASE_MODE: f64 = 31.0;

/// How AE lays out a stroke's property.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Menu,
    /// A number between two.
    Number(f64, f64),
    Angle,
    Color,
    /// A fraction of the layer's size.
    Point,
    Scale,
    /// A layer's id.
    Layer,
}

/// A property of a stroke: its group, matchName and layout, and the value it
/// has when the file leaves it out.
pub(super) struct Property {
    pub group: Option<&'static str>,
    pub mn: &'static str,
    pub kind: Kind,
    pub default: Value,
}

impl Property {
    pub fn path(&self) -> Vec<&'static str> {
        self.group.into_iter().chain([self.mn]).collect()
    }
    /// One of the Clone Stamp's.
    pub fn clones(&self) -> bool {
        self.mn.starts_with("ADBE Paint Clone")
    }
}

const fn own(mn: &'static str, kind: Kind, default: Value) -> Property {
    Property {
        group: None,
        mn,
        kind,
        default,
    }
}
const fn option(mn: &'static str, kind: Kind, default: Value) -> Property {
    Property {
        group: Some(OPTIONS),
        mn,
        kind,
        default,
    }
}
const fn transform(mn: &'static str, kind: Kind, default: Value) -> Property {
    Property {
        group: Some(TRANSFORM_GROUP),
        mn,
        kind,
        default,
    }
}

const PERCENT: Kind = Kind::Number(0.0, 100.0);
const SECONDS: Kind = Kind::Number(-10_800.0, 10_800.0);

/// In AE's order.
pub(super) static PROPERTIES: [Property; 20] = [
    own("ADBE Paint Transfer Mode", Kind::Menu, Value::Float(1.0)),
    option("ADBE Paint Begin", PERCENT, Value::Float(0.0)),
    option("ADBE Paint End", PERCENT, Value::Float(100.0)),
    option(
        "ADBE Paint Color",
        Kind::Color,
        Value::Color([1.0, 0.0, 0.0, 1.0]),
    ),
    option(
        "ADBE Paint Diameter",
        Kind::Number(1.0, 200.0),
        Value::Float(13.0),
    ),
    option("ADBE Paint Angle", Kind::Angle, Value::Float(0.0)),
    option("ADBE Paint Hardness", PERCENT, Value::Float(0.0)),
    option("ADBE Paint Roundness", PERCENT, Value::Float(100.0)),
    option(
        "ADBE Paint Tip Spacing",
        Kind::Number(1.0, 1000.0),
        Value::Float(25.0),
    ),
    option("ADBE Paint Target Channels", Kind::Menu, Value::Float(1.0)),
    option("ADBE Paint Opacity", PERCENT, Value::Float(100.0)),
    option("ADBE Paint Flow", PERCENT, Value::Float(100.0)),
    option("ADBE Paint Clone Layer", Kind::Layer, Value::Float(0.0)),
    option(
        "ADBE Paint Clone Position",
        Kind::Point,
        Value::Vec2([0.0; 2]),
    ),
    option("ADBE Paint Clone Time", SECONDS, Value::Float(0.0)),
    option("ADBE Paint Clone Time Shift", SECONDS, Value::Float(0.0)),
    transform(
        "ADBE Paint Anchor Point",
        Kind::Point,
        Value::Vec2([0.0; 2]),
    ),
    transform("ADBE Paint Position", Kind::Point, Value::Vec2([0.0; 2])),
    transform("ADBE Paint Scale", Kind::Scale, Value::Vec2([100.0; 2])),
    transform("ADBE Paint Rotation", Kind::Angle, Value::Float(0.0)),
];

/// What the pen changed while drawing: AE's chunk and BAE's attribute.
pub(super) const PRESSURES: [([u8; 4], &str); 5] = [
    (*b"dmtr", "pressure:diameter"),
    (*b"opct", "pressure:opacity"),
    (*b"flow", "pressure:flow"),
    (*b"angl", "pressure:angle"),
    (*b"rndn", "pressure:roundness"),
];
/// When the brush passed each vertex.
pub(super) const TIMING: &str = "timing";

/// The strokes of a Paint effect's `ADBE Paint Group`, oldest first (as BAE
/// keeps them). `size`: what points are a fraction of; `layer_ref` finds a
/// layer of the comp by its id.
pub(super) fn read(
    group: &Chunk<'_>,
    size: [f64; 3],
    cx: &PropContext<'_>,
    layer_ref: &dyn Fn(u32) -> Option<bae_model::PrimPath>,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    let mut found = Vec::new();
    let mut kind = 0;
    for c in &group.children {
        if c.is(b"pnta") {
            kind = Fields(c.data).u32(0).unwrap_or(0);
        } else if c.is_list(b"tdgp") {
            found.push((std::mem::take(&mut kind), c));
        }
    }
    let mut out: Vec<PrimTree> = Vec::new();
    for (kind, c) in found.into_iter().rev() {
        let stroke = stroke(c, kind, &out, size, cx, layer_ref, report);
        out.push(stroke);
    }
    out
}

fn stroke(
    group: &Chunk<'_>,
    kind: u32,
    taken: &[PrimTree],
    size: [f64; 3],
    cx: &PropContext<'_>,
    layer_ref: &dyn Fn(u32) -> Option<bae_model::PrimPath>,
    report: &mut Vec<ReportItem>,
) -> PrimTree {
    let mut spec = PrimSpec::def(PrimType::PAINT_STROKE);
    let s = &mut spec;
    let (tool, base) = match kind {
        CLONE => ("clone", "Clone"),
        ERASER => ("eraser", "Eraser"),
        _ => ("brush", "Brush"),
    };
    let display = group_name(group).unwrap_or_else(|| format!("{base} {}", taken.len() + 1));
    let name = unique_name(&sanitize(&display, "stroke"), |n| {
        taken.iter().any(|t| t.name == n)
    });
    let path = format!("{}/{name}", cx.path);
    set(s, "name", Value::String(display));
    if !group_enabled(group) {
        set(s, "enabled", Value::Bool(false));
    }
    set(s, "tool", Value::Enum(tool.into()));
    if kind == ERASER {
        set(s, "erase", Value::Enum("paint".into()));
    }
    for p in &PROPERTIES {
        let c = match p.group {
            Some(g) => group.group_item(g).and_then(|g| g.group_item(p.mn)),
            None => group.group_item(p.mn),
        };
        if p.clones() && kind != CLONE {
            continue;
        }
        let key = names::encode_names(&p.path());
        if p.kind == Kind::Layer {
            // None: the layer painted on.
            if let Some(source) = c
                .and_then(|c| c.child(b"tdpi"))
                .and_then(|i| Fields(i.data).u32(0))
                .filter(|id| *id != 0)
            {
                match layer_ref(source) {
                    Some(l) => set(s, &key, Value::PrimRef(l)),
                    None => unsupported(report, &path, Some(p.mn), NOT_READ_YET),
                }
            }
            continue;
        }
        // Lock Source Time: AE shows the time it is locked to instead of the
        // shift.
        if p.mn == "ADBE Paint Clone Time" && c.is_some_and(|c| !hidden(c)) {
            set(s, "clone:lock_time", Value::Bool(true));
        }
        let (units, ty) = match p.kind {
            Kind::Point => (size, PARAM_POINT),
            Kind::Scale => ([1.0; 3], PARAM_POINT),
            Kind::Color => ([1.0 / 255.0; 3], PARAM_COLOR),
            _ => ([1.0; 3], 0),
        };
        let attr = c.filter(|c| c.is_list(b"tdbs")).and_then(|c| {
            raw_prop(c)
                .into_attr(p.mn, units, cx.clock, cx.layer, report, &path)
                .map(|a| reshape(a, ty))
        });
        s.attrs.insert(
            key.into(),
            attr.unwrap_or_else(|| AttrSpec::with_value(p.default.clone())),
        );
    }
    // A white stroke in the mode that takes the layer away is an Eraser of
    // Layer Source & Paint.
    let at = |mn: &str, v: Value| {
        let p = PROPERTIES.iter().find(|p| p.mn == mn);
        p.and_then(|p| s.attrs.get(&names::encode_names(&p.path())))
            .is_some_and(|a| a.keyframes.is_empty() && a.value == Some(v))
    };
    if tool == "brush"
        && at("ADBE Paint Transfer Mode", Value::Float(ERASE_MODE))
        && at("ADBE Paint Color", Value::Color([1.0; 4]))
    {
        set(s, "tool", Value::Enum("eraser".into()));
        set(s, "erase", Value::Enum("layer_and_paint".into()));
    }
    // Start and length (none: the stroke never shows).
    let span = group
        .group_item(DURATION)
        .and_then(|c| raw_prop(c).cdat)
        .map_or_else(|| vec![0.0; 2], |d| doubles(d, 2));
    if let [start, length] = span[..] {
        set(s, "in_point", time(start));
        set(s, "out_point", time(start + length));
    }
    if let Some(oms) = group.group_item(SHAPE).filter(|c| c.is_list(b"om-s")) {
        if let Some(a) = shape_property(
            oms,
            (size[0], size[1]),
            cx.clock,
            cx.layer,
            &path,
            SHAPE,
            report,
        ) {
            s.attrs.insert(names::encode_names(&[SHAPE]).into(), a);
        }
        // How it was drawn: with the first path (a keyed one keeps its own,
        // BAE one for all).
        if let Some(drawn) = oms
            .list_child(b"omks")
            .and_then(|o| o.list_child(b"shap"))
            .and_then(|p| p.list_child(b"pnts"))
        {
            drawing(drawn, s);
        }
    }
    PrimTree {
        name,
        spec,
        children: Vec::new(),
    }
}

/// How a path was drawn (`pnts`), as BAE keeps it: pairs of the time (0–1)
/// and the vertex reached, and pairs of the time and the pen's factor where
/// it is not 1 throughout.
fn drawing(pnts: &Chunk<'_>, spec: &mut PrimSpec) {
    let list = |tag: &[u8; 4], stride: usize| -> Vec<[f64; 2]> {
        pnts.child(tag)
            .map(|c| {
                c.data
                    .chunks_exact(stride)
                    .filter_map(|r| {
                        let f = Fields(r);
                        let v = if stride == 16 {
                            f.f64(8)
                        } else {
                            f.f32(8).map(f64::from)
                        };
                        Some([f.f64(0)?, v?])
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let flat = |pairs: Vec<[f64; 2]>| Value::FloatList(pairs.into_iter().flatten().collect());
    let times = list(b"tmds", 16);
    // Two vertices: from one to the other, whatever the time.
    if times.len() > 2 {
        set(spec, TIMING, flat(times));
    }
    for (tag, attr) in &PRESSURES {
        let factors = list(tag, 12);
        if factors.iter().any(|[_, v]| *v != 1.0) {
            set(spec, attr, flat(factors));
        }
    }
}

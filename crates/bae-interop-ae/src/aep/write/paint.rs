//! A Paint effect's strokes ([`super::super::paint`]), laid out as AE 26.2.1
//! lays out its own.

use super::super::paint::{
    self, ATOM, BRUSH, CLONE, DURATION, ERASE_MODE, ERASER, Kind, PRESSURES, PROPERTIES, SHAPE,
    TIMING,
};
use super::property::{FILL_OPACITY, PAINT_ANGLE, PAINT_MENU, PAINT_PAIR, PAINT_POINT, PAINT_SPAN};
use super::*;

/// What a script gives a new stroke; AE draws it like [`BRUSH`].
const NEW_BRUSH: u32 = 0;
/// AE's range of a scale and of a stroke's start and length.
const WIDE: (f64, f64) = (-32_000.0, 32_000.0);

/// Whether `t` is an Eraser of Layer Source & Paint.
fn erases_layer(t: &PrimTree) -> bool {
    string(t, "tool") == Some("eraser")
        && !matches!(string(t, "erase"), Some("paint" | "last_stroke"))
}

impl Chunks {
    /// The strokes of `effect`, the topmost first as AE lists them; `size`:
    /// what points are a fraction of, `layer`: the id of the layer they are on,
    /// `layer_id`: a layer's id by its path.
    pub(super) fn strokes(
        &mut self,
        effect: &PrimTree,
        timing: Timing,
        size: [f64; 3],
        layer: u32,
        layer_id: &dyn Fn(&str) -> Option<u32>,
    ) -> Result<()> {
        let mut group = Self::group("-_0_/-");
        for t in effect.children.iter().rev() {
            if t.spec.prim_type.as_ref() != Some(&bae_model::PrimType::PAINT_STROKE) {
                continue;
            }
            group.match_name(ATOM);
            group.number(
                b"pnta",
                match string(t, "tool") {
                    Some("clone") => CLONE,
                    Some("eraser") if erases_layer(t) => BRUSH,
                    Some("eraser") => ERASER,
                    _ => NEW_BRUSH,
                },
            );
            group.list(b"tdgp", Self::stroke(t, timing, size, layer, layer_id)?);
        }
        self.subgroup(paint::GROUP, group);
        Ok(())
    }

    fn stroke(
        t: &PrimTree,
        timing: Timing,
        size: [f64; 3],
        layer: u32,
        layer_id: &dyn Fn(&str) -> Option<u32>,
    ) -> Result<Self> {
        let mut out = Self::named(t);
        let clone = string(t, "tool") == Some("clone");
        let locked = flag(t, "clone:lock_time", false);
        let mut groups: Vec<(&str, Self)> = Vec::new();
        for p in &PROPERTIES {
            // The stroke's own first, then its groups in AE's order.
            let to = match p.group {
                None => &mut out,
                Some(g) => {
                    if groups.last().is_none_or(|(name, _)| *name != g) {
                        groups.push((g, Self::group("-_0_/-")));
                    }
                    &mut groups.last_mut().expect("pushed").1
                }
            };
            let start = to.0.len();
            let held = t.spec.attrs.get(&names::encode_names(&p.path()));
            if p.kind == Kind::Layer {
                let source = held.and_then(|a| a.value.as_ref()?.as_prim_ref());
                // None is this layer; AE names it, and draws nothing for 0.
                let own = if clone { layer } else { 0 };
                let id = source.and_then(|r| layer_id(r.as_str())).unwrap_or(own);
                to.reference(p.mn, timing, b"tdpi", id);
                if !clone {
                    to.hide(start);
                }
                continue;
            }
            // An Eraser of Layer Source & Paint is a white stroke in the mode
            // that takes away.
            let eraser = match p.mn {
                "ADBE Paint Transfer Mode" => Some(Value::Float(ERASE_MODE)),
                "ADBE Paint Color" => Some(Value::Color([1.0; 4])),
                _ => None,
            }
            .filter(|_| erases_layer(t))
            .map(AttrSpec::with_value);
            let default = AttrSpec::with_value(p.default.clone());
            // A mode BAE has and AE's strokes do not: Normal.
            let known = |a: &&AttrSpec| !matches!(a.value, Some(Value::Enum(_)));
            let a = eraser.as_ref().or(held.filter(known)).unwrap_or(&default);
            // Left out at its default; the Clone Stamp's own are shown by
            // being there.
            if a.keyframes.is_empty()
                && a.expression.is_none()
                && a.value.as_ref() == Some(&p.default)
                && !(p.clones() && clone)
            {
                continue;
            }
            let (kind, range, units) = match p.kind {
                Kind::Menu => (PAINT_MENU, None, [1.0; 3]),
                Kind::Number(lo, hi) => (FILL_OPACITY, Some((lo, hi)), [1.0; 3]),
                Kind::Angle => (PAINT_ANGLE, None, [1.0; 3]),
                Kind::Point => (PAINT_POINT, None, size),
                Kind::Scale => (PAINT_PAIR, Some(WIDE), [1.0; 3]),
                Kind::Color | Kind::Layer => {
                    to.property(p.mn, a, timing, [1.0; 3])?;
                    continue;
                }
            };
            to.stroke_value(p.mn, a, timing, units, (kind, range, size[0] / size[1]))?;
            // Hidden: the mode (AE shows it in its own column), and the clone
            // time Lock Source Time does not use.
            if p.mn == "ADBE Paint Transfer Mode"
                || p.mn == "ADBE Paint Clone Time" && !locked
                || p.mn == "ADBE Paint Clone Time Shift" && locked
            {
                to.hide(start);
            }
        }
        let start = time(t, "in_point", 0.);
        let span = [start, time(t, "out_point", start) - start];
        let at = out.0.len();
        out.stroke_value(
            DURATION,
            &AttrSpec::with_value(Value::Vec2(span)),
            timing,
            [1.0; 3],
            (PAINT_SPAN, Some(WIDE), 1.0),
        )?;
        out.hide(at);
        if let Some(a) = t.spec.attrs.get(&names::encode_names(&[SHAPE])) {
            out.stroke_path(SHAPE, a, timing, [size[0], size[1]], t)?;
        }
        for (mn, g) in groups {
            out.subgroup(mn, g);
        }
        Ok(out.end())
    }

    /// Hides the property written from `start` (its `tdsb` bit 1).
    pub(super) fn hide(&mut self, start: usize) {
        let at = start + 48 + 12;
        debug_assert_eq!(&self.0[at..at + 4], b"tdsb");
        self.0[at + 11] |= 2;
    }
}

/// How the path `p` of stroke `t` was drawn (`pnts`): what BAE kept, or at an
/// even speed without a pen.
pub(super) fn drawing(t: &PrimTree, p: &bae_model::BezierPath) -> Chunks {
    let pairs = |attr: &str| match value(t, attr) {
        Some(Value::FloatList(v)) => v.as_chunks::<2>().0.to_vec(),
        _ => Vec::new(),
    };
    let last = p.vertices.len().saturating_sub(1) as f64;
    let mut times = pairs(TIMING);
    // Not this path's (its vertices changed since): an even speed.
    if times.last().is_none_or(|[_, v]| (v - last).abs() > 1e-9) {
        times = bae_model::stroke::even_timing(p)
            .into_iter()
            .enumerate()
            .map(|(i, t)| [t, i as f64])
            .collect();
    }
    let mut out = Chunks::default();
    let bytes = |rows: &[[f64; 2]]| {
        rows.iter()
            .flatten()
            .flat_map(|v| v.to_be_bytes())
            .collect()
    };
    let times: Vec<u8> = bytes(&times);
    out.leaf(b"tmds", &times);
    let mut ends = [0; 18];
    double(&mut ends, 9, 1.0);
    ends[17] = 1;
    out.leaf(b"tpsp", &ends);
    for (tag, attr) in &PRESSURES {
        let mut factors = pairs(attr);
        if factors.is_empty() {
            factors = vec![[0.0, 1.0], [1.0, 1.0]];
        }
        let data: Vec<u8> = factors
            .iter()
            .flat_map(|[t, v]| {
                let mut row = t.to_be_bytes().to_vec();
                row.extend((*v as f32).to_be_bytes());
                row
            })
            .collect();
        out.leaf(tag, &data);
    }
    out
}

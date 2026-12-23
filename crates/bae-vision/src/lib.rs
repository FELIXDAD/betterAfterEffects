//! Layer-space stroke samples shared by the document command and the GPU renderer.
use bae_model::{Time, Value};

pub const ROTO: &str = "ADBE Samurai";
/// Internal effect parameters outside AE's public controls.
pub const STROKES: u32 = 0;
pub const EDGE_STROKES: u32 = 50_005;
pub const SPAN: u32 = 50_001;
pub const FROZEN: u32 = 50_002;
/// Bake stores the signed distance to the outline (32 layer pixels from 0 to
/// 1, more inside), the refine coverage and the distance expected from the
/// frame before in RGB.
pub const BAKE: u32 = 50_003;
/// Comp start, layer start (flicks) and stretch (%) at bake time.
pub const FROZEN_TIMING: u32 = 50_004;
/// [`FROZEN_DISTANCE`] when the frozen matte stores the [`BAKE`] channels as
/// they are now, 2 when it stores those of the engine before, and absent for
/// mattes frozen before that, which store the confidence in alpha.
pub const FROZEN_FORMAT: u32 = 50_006;
pub const FROZEN_DISTANCE: i64 = 3;
/// Layer panel view of the matte, set on the previewed effect only (never
/// stored): [`VIEW_BOUNDARY`] or [`VIEW_OVERLAY`]; absent or 0 renders the
/// matte.
pub const VIEW: u32 = 50_007;
pub const VIEW_BOUNDARY: i64 = 1;
pub const VIEW_OVERLAY: i64 = 2;
/// Alpha Boundary / Overlay colour and the overlay's opacity (`Color`).
pub const VIEW_COLOR: u32 = 50_008;
/// Refine Edge X-ray: the refined region shows its matte in grey (`Bool`).
pub const XRAY: u32 = 50_009;
/// A mode per STROKES segment. 0 (also absent) is Object Matte, 1 is
/// the exact Selection Brush and 2 is local Quick Selection.
pub const STROKE_MODES: u32 = 50_010;
pub const SEGMENT_SHADER: &str = include_str!("segment.wgsl");

/// Consecutive segments preserve pen order and the source time of each seed.
/// Layout: layer time in flicks, signed brush radius, start.xy, end.xy.
pub const SEGMENT_LEN: usize = 6;
pub fn append_stroke(data: &mut Vec<f64>, time: Time, radius: f64, points: &[[f64; 2]]) {
    let Some(first) = points.first() else { return };
    for (start, end) in std::iter::once(first).chain(points).zip(points) {
        data.extend([time.0 as f64, radius, start[0], start[1], end[0], end[1]]);
    }
}

pub fn segments(value: Option<&Value>) -> &[[f64; SEGMENT_LEN]] {
    match value {
        Some(Value::FloatList(data)) => data.as_chunks().0,
        _ => &[],
    }
}

/// Endpoints of a single span, including the legacy encoding. Multiple
/// independent ranges must be queried with `spans` to preserve their gaps.
pub fn span(value: Option<&Value>) -> Option<[Time; 2]> {
    match value {
        Some(Value::Vec2([a, b])) => Some([Time(*a as i64), Time(*b as i64)]),
        Some(Value::FloatList(data)) if data.len() == 3 => {
            Some([Time(data[0] as i64), Time(data[2] as i64)])
        }
        _ => None,
    }
}

/// Inclusive layer times. An edit on either side of the base travels only
/// away from it. Thus corrections never affect frames already worked on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Time,
    pub base: Time,
    pub end: Time,
}

impl Span {
    pub fn contains(self, t: Time) -> bool {
        (self.start..=self.end).contains(&t)
    }

    pub fn reaches(self, seed: Time, target: Time) -> bool {
        self.contains(target) && (self.base.min(target)..=self.base.max(target)).contains(&seed)
    }
}

/// Old projects have one pair of endpoints and an implicit first base.
/// New projects store disjoint [start, base, end] triples in time order.
pub fn spans(value: Option<&Value>, strokes: Option<&Value>) -> Vec<Span> {
    if let Some(Value::FloatList(data)) = value {
        return data
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|v| {
                let t = Span {
                    start: Time(v[0] as i64),
                    base: Time(v[1] as i64),
                    end: Time(v[2] as i64),
                };
                t.contains(t.base).then_some(t)
            })
            .collect();
    }
    let Some(first) = segments(strokes).first() else {
        return Vec::new();
    };
    let [start, end] = span(value).unwrap_or([Time::MIN, Time::MAX]);
    if start > end {
        return Vec::new();
    }
    // A legacy trim could exclude the seed. Keep its original influence.
    vec![Span {
        start,
        base: Time(first[0] as i64),
        end,
    }]
}

pub fn span_value(spans: &[Span]) -> Value {
    Value::FloatList(
        spans
            .iter()
            .flat_map(|s| [s.start, s.base, s.end].map(|t| t.0 as f64))
            .collect(),
    )
}

/// Sampling policies for reconstructing the transparent part of a layer.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FillMethod {
    #[default]
    Object,
    Surface,
    EdgeBlend,
}
#[derive(Clone, Copy, Default)]
pub struct FillSettings {
    pub method: FillMethod,
    pub expansion: u32,
    /// Fraction of the local exposure difference to compensate on temporal samples.
    pub lighting: f32,
    /// Return the whole frame with the fill in place (Create Reference
    /// Frame), not the patch alone.
    pub whole_frame: bool,
}
/// Layer attribute (`Bool`) marking a reference frame layer: Content-Aware
/// Fill follows the reference frames above the layer it fills.
pub const REFERENCE_FRAME: &str = "vision:reference_frame";
pub const FILL_SHADER: &str = include_str!("fill.wgsl");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_range_uses_the_first_stroke_as_its_base() {
        let mut data = Vec::new();
        for time in [5, 2, 7] {
            append_stroke(&mut data, Time(time), 3., &[[2., 1.]]);
        }
        let strokes = Value::FloatList(data);
        let legacy = Value::Vec2([1., 9.]);
        let ranges = spans(Some(&legacy), Some(&strokes));
        assert_eq!(ranges.len(), 1);
        let r = ranges[0];
        assert_eq!(r.base, Time(5));
        assert!(r.reaches(Time(5), Time(1)) && r.reaches(Time(5), Time(9)));
        assert!(r.reaches(Time(2), Time(1)) && !r.reaches(Time(2), Time(7)));
        assert!(!r.reaches(Time(7), Time(10)));
        let saved = span_value(&ranges);
        assert_eq!(span(Some(&legacy)), span(Some(&saved)));
        assert_eq!(spans(Some(&saved), Some(&strokes)), ranges);
    }
}

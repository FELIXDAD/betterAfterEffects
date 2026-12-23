//! Hue/Saturation (`ADBE HUE SATURATION`) as AE 26.2 renders it.
//!
//! AE keeps Master and six hue ranges (Reds … Magentas), each with its own
//! hue, saturation and lightness, in the Channel Range data (`param 3`, AE's
//! 45 big-endian integers: Master's three values, then per range its four
//! range points in degrees and its three values). Hue, Saturation and
//! Lightness (params 4–6) show the range Channel Control selects, so they
//! stand for that slot.
//!
//! BAE keeps the data as those 45 numbers so that it animates as AE's does,
//! straight per number (a range point going from 345° to 15° passes 180°).
//! While the data is keyframed it gives every slot's values, the shown one
//! included; otherwise Hue, Saturation and Lightness give the shown slot's.
//!
//! A range weighs a pixel by the input's hue (AE scales it to 0–359): 1
//! between the inner points, linear over the falloff outside them. Hue shifts add up (Master + Σ weight × range hue). Master
//! lightness moves towards white or black; a range's lightness moves the
//! colour within its own chroma (towards its largest or smallest channel).
//! Saturation scales the chroma about its mid-point: Master's gain 1 + s for
//! s ≤ 0 and 1 / (1 − s) above, times 1 + Σ weight × (range gain − 1), one
//! scaling limited to the channels' 0–1 range (not in 32 bpc).
use super::{PixelCode, STORED};
use crate::catalog::DefBuilder;
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect};
use bae_model::{EffectDef, ParamKind, Value};
use bae_plugin::declarative::{PixelFunction, render_chain};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError};

pub(super) static CODE: PixelCode = PixelCode {
    source: &[STORED, bae_gpu::wgsl!("hue_saturation.wgsl")],
    uniform: "HueSat",
    function: "hue_saturation",
    bytes: 64 + 6 * 32,
};

/// AE's default range points (Reds, Yellows, Greens, Cyans, Blues, Magentas).
const RANGES: [[i32; 4]; 6] = [
    [315, 345, 15, 45],
    [15, 45, 75, 105],
    [75, 105, 135, 165],
    [135, 165, 195, 225],
    [195, 225, 255, 285],
    [255, 285, 315, 345],
];

/// Master and the six ranges as stored in the Channel Range data.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelRange {
    /// Hue, saturation, lightness of Master, then of each range.
    pub values: [[f64; 3]; 7],
    /// Each range's outer, inner, inner and outer points in degrees.
    pub ranges: [[i32; 4]; 6],
}

impl Default for ChannelRange {
    fn default() -> Self {
        Self {
            values: [[0.0; 3]; 7],
            ranges: RANGES,
        }
    }
}

impl ChannelRange {
    /// Reads AE's 180-byte Channel Range data.
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        let words: Vec<i32> = data
            .get(..180)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| i32::from_be_bytes(*w))
            .collect();
        let mut out = Self::default();
        out.values[0] = [0, 1, 2].map(|k| f64::from(words[k]));
        for (r, chunk) in words[3..].as_chunks::<7>().0.iter().enumerate() {
            out.ranges[r] = [chunk[0], chunk[1], chunk[2], chunk[3]];
            out.values[r + 1] = [4, 5, 6].map(|k| f64::from(chunk[k]));
        }
        Some(out)
    }

    /// Reads the data an instance holds: BAE's 45 numbers (rounded, as AE
    /// keeps whole numbers) or AE's bytes.
    pub fn from_value(data: Option<&Value>) -> Option<Self> {
        match data? {
            Value::Bytes(b) => Self::from_bytes(b),
            Value::FloatList(v) if v.len() >= 45 => {
                let w = |k: usize| v[k].round();
                let mut out = Self::default();
                out.values[0] = [w(0), w(1), w(2)];
                for r in 0..6 {
                    let at = 3 + 7 * r;
                    out.ranges[r] = [0, 1, 2, 3].map(|k| (w(at + k) as i32).rem_euclid(360));
                    out.values[r + 1] = [4, 5, 6].map(|k| w(at + k));
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// The data as BAE keeps it: AE's 45 numbers.
    pub fn to_value(&self) -> Value {
        let mut words: Vec<f64> = self.values[0].to_vec();
        for (range, values) in self.ranges.iter().zip(&self.values[1..]) {
            words.extend(range.map(f64::from));
            words.extend(values);
        }
        Value::FloatList(words)
    }

    /// AE's 180-byte layout (the values rounded, as AE keeps them).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut words: Vec<i32> = self.values[0].map(|v| v.round() as i32).to_vec();
        for (range, values) in self.ranges.iter().zip(&self.values[1..]) {
            words.extend(range);
            words.extend(values.map(|v| v.round() as i32));
        }
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    /// Range `r`'s (0 Reds … 5 Magentas) outer, inner, inner and outer
    /// points in degrees.
    pub fn points(&self, r: usize) -> [i32; 4] {
        self.ranges[r.min(5)]
    }

    /// Moves point `k` of range `r` to `deg`, keeping the points in their
    /// order around the circle (each stops at its neighbours).
    pub fn move_point(&mut self, r: usize, k: usize, deg: i32) {
        let p = self.ranges[r.min(5)];
        // The points unwrapped from the first: increasing, within a turn.
        let mut u = [0i32; 4];
        for i in 1..4 {
            u[i] = u[i - 1] + (p[i] - p[i - 1]).rem_euclid(360);
        }
        let near = u[k] + ((deg - p[k] + 180).rem_euclid(360) - 180);
        let lo = if k == 0 { u[3] - 360 } else { u[k - 1] };
        let hi = if k == 3 { u[0] + 360 } else { u[k + 1] };
        let moved = near.clamp(lo, hi);
        self.ranges[r.min(5)][k] = (p[0] + moved).rem_euclid(360);
    }

    /// How much range `r` covers `hue`: 1 between its inner points, falling
    /// to 0 at the outer ones.
    fn weight(&self, r: usize, hue: f64) -> f64 {
        let [o0, i0, i1, o1] = self.ranges[r].map(f64::from);
        let at = |deg: f64| (deg - o0).rem_euclid(360.0);
        let (u, a, b, c) = (at(hue), at(i0), at(i1), at(o1));
        if u <= a {
            if a > 0.0 { u / a } else { 1.0 }
        } else if u <= b {
            1.0
        } else if u <= c && c > b {
            (c - u) / (c - b)
        } else {
            0.0
        }
    }

    /// What the settings make of the fully saturated `hue`: its hue in
    /// degrees, saturation (0–1) and lightness (−1 black … 1 white), for
    /// Effect Controls' output bar.
    pub fn output(&self, hue: f64) -> [f64; 3] {
        let mut out = self.values[0];
        for r in 0..6 {
            let w = self.weight(r, hue);
            for k in 0..3 {
                out[k] += w * self.values[r + 1][k];
            }
        }
        [
            (hue + out[0]).rem_euclid(360.0),
            (1.0 + out[1] / 100.0).clamp(0.0, 1.0),
            (out[2] / 100.0).clamp(-1.0, 1.0),
        ]
    }

    /// Channel Control going from slot `from` (Hue, Saturation and Lightness
    /// showing `shown`) to slot `to` (0 = Master): the data keeping `shown` in
    /// `from`, and the values the controls show for `to`.
    pub fn switch(
        data: Option<&Value>,
        from: usize,
        shown: [f64; 3],
        to: usize,
    ) -> (Value, [f64; 3]) {
        let mut c = Self::from_value(data).unwrap_or_default();
        c.values[from.min(6)] = shown;
        (c.to_value(), c.values[to.min(6)])
    }
}

/// Saturation `s` (−100..100) as a chroma gain minus one.
fn gain(s: f64) -> f64 {
    let s = s / 100.0;
    if s > 0.0 {
        1.0 / (1.0 - s.min(0.992)) - 1.0
    } else {
        s
    }
}

#[derive(Debug)]
pub(crate) struct HueSaturation {
    pub def: EffectDef,
    in_chain: PixelFunction,
}

impl HueSaturation {
    pub fn new() -> (Self, Vec<(u32, String)>) {
        let mut b = DefBuilder::new("ADBE HUE SATURATION", "Hue/Saturation", "Color Correction")
            .popup(
                2,
                "Channel Control",
                "通道控制",
                1,
                &[
                    "Master", "Reds", "Yellows", "Greens", "Cyans", "Blues", "Magentas",
                ],
            );
        b.push(
            3,
            "Channel Range",
            "通道范围",
            ParamKind::ArbitraryData,
            Some(ChannelRange::default().to_value()),
        );
        b.push(
            4,
            "Master Hue",
            "主色相",
            ParamKind::Angle,
            Some(Value::Float(0.0)),
        );
        b = b
            .slider(
                5,
                "Master Saturation",
                "主饱和度",
                0.0,
                [-100.0, 100.0],
                [-100.0, 100.0],
                0,
                "none",
            )
            .slider(
                6,
                "Master Lightness",
                "主亮度",
                0.0,
                [-100.0, 100.0],
                [-100.0, 100.0],
                0,
                "none",
            )
            .checkbox(7, "Colorize", "彩色化", false);
        b.push(
            8,
            "Colorize Hue",
            "着色色相",
            ParamKind::Angle,
            Some(Value::Float(0.0)),
        );
        b = b
            .slider(
                9,
                "Colorize Saturation",
                "着色饱和度",
                25.0,
                [0.0, 100.0],
                [0.0, 100.0],
                0,
                "none",
            )
            .slider(
                10,
                "Colorize Lightness",
                "着色亮度",
                0.0,
                [-100.0, 100.0],
                [-100.0, 100.0],
                0,
                "none",
            );
        let (mut def, zh) = b.build();
        for p in &mut def.params {
            // AE: the values live in the Channel Range data, which animates;
            // the controls do not.
            if (4..=6).contains(&p.id) {
                p.flags.cannot_animate = true;
                p.flags.cannot_time_vary = true;
            }
        }
        let of_chain = def.clone();
        let effect = Self {
            in_chain: CODE.in_chain(move |p| uniform(&of_chain, p)),
            def,
        };
        (effect, zh)
    }

    /// Master and the ranges for these parameters: the Channel Range data,
    /// with the selected slot taken from Hue, Saturation and Lightness.
    fn channels(p: &Params<'_>) -> ChannelRange {
        let mut c = ChannelRange::from_value(p.raw(3)).unwrap_or_default();
        if !p.p.parameter_keys.iter().any(|k| k.id == 3) {
            c.values[(p.popup(2).clamp(1, 7) - 1) as usize] = [p.f(4), p.f(5), p.f(6)];
        }
        c
    }
}

impl Effect for HueSaturation {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn per_pixel(&self, _p: &EffectParams<'_>) -> Option<&dyn std::any::Any> {
        Some(&self.in_chain)
    }
    fn render_chain(
        &self,
        ctx: &mut EncodeContext<'_>,
        chain: &[(&dyn std::any::Any, EffectParams<'_>)],
        input: &GpuImage,
        roi: IRect,
    ) -> Result<Option<GpuImage>, RenderError> {
        render_chain(ctx, chain, input, roi)
    }
    // Whether the Channel Range data is keyframed decides where the shown
    // slot's values come from.
    fn parameter_keys(&self) -> bool {
        true
    }
    fn parameter_ids(&self) -> &'static [u32] {
        &[3]
    }
    fn keeps_opaque(&self, _: &RenderEffect) -> bool {
        true
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl TargetEffect for HueSaturation {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, p, input, roi, |target, input, roi| {
            let roi = roi.intersect(&input.rect);
            match uniform(&self.def, p) {
                Some(u) if !roi.is_empty() => CODE.draw(target, u, input, roi),
                _ => Ok(input.clone()),
            }
        })
    }
}

/// What the shader needs but the origin. `None`: nothing changes.
fn uniform(def: &EffectDef, p: &EffectParams<'_>) -> Option<UniformWriter> {
    let how = p.store();
    let p = Params::new(def, p);
    let colorize = p.b(7);
    let c = HueSaturation::channels(&p);
    if !colorize && c.values.iter().flatten().all(|v| *v == 0.0) {
        return None;
    }
    let f = |id| p.f(id) as f32;
    let mut u = UniformWriter::with_size(CODE.bytes);
    let [h, s, l] = c.values[0];
    u.u32(8, how as u32)
        .u32(12, u32::from(colorize))
        .f32s(
            16,
            &[
                (h / 360.0) as f32,
                (1.0 + gain(s)) as f32,
                (l / 100.0) as f32,
                0.0,
            ],
        )
        .f32s(32, &[f(8) / 360.0, f(9) / 100.0, f(10) / 100.0, 0.0]);
    for (r, (range, [h, s, l])) in c.ranges.iter().zip(&c.values[1..]).enumerate() {
        u.f32s(64 + r * 32, &range.map(|d| d as f32)).f32s(
            80 + r * 32,
            &[(h / 360.0) as f32, gain(*s) as f32, (l / 100.0) as f32, 0.0],
        );
    }
    Some(u)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Choosing Reds keeps Master's shown values and shows Reds' stored ones.
    #[test]
    fn range_points_keep_their_order() {
        let mut c = ChannelRange::default();
        // Reds: 315, 345, 15, 45. The inner left stops at the inner right.
        c.move_point(0, 1, 30);
        assert_eq!(c.points(0), [315, 15, 15, 45]);
        // The outer left moves freely to the left, across 0°.
        c.move_point(0, 0, 300);
        assert_eq!(c.points(0), [300, 15, 15, 45]);
        // Reds' middle is all Reds.
        let c = ChannelRange {
            values: {
                let mut v = [[0.0; 3]; 7];
                v[1][0] = 90.0;
                v
            },
            ..ChannelRange::default()
        };
        assert_eq!(c.output(0.0)[0], 90.0);
        assert_eq!(c.output(180.0)[0], 180.0);
    }

    #[test]
    fn switching_ranges_keeps_each_slot() {
        let mut stored = ChannelRange::default();
        stored.values[1] = [90.0, -50.0, 20.0];
        let data = stored.to_bytes();
        assert_eq!(ChannelRange::from_bytes(&data), Some(stored.clone()));
        let bytes = Value::Bytes(data);
        let (data, shown) = ChannelRange::switch(Some(&bytes), 0, [10.0, 0.0, 5.0], 1);
        assert_eq!(shown, [90.0, -50.0, 20.0]);
        // The data becomes AE's 45 numbers.
        assert!(matches!(&data, Value::FloatList(v) if v.len() == 45));
        let c = ChannelRange::from_value(Some(&data)).unwrap();
        assert_eq!(c.values[0], [10.0, 0.0, 5.0]);
        assert_eq!(c.ranges, RANGES);
        assert_eq!(
            ChannelRange::from_value(Some(&stored.to_value())),
            Some(stored)
        );
    }

    /// Halfway between two keyframes of the numbers, a point going from 345°
    /// to 15° is at 180° (AE interpolates the numbers, not around the circle),
    /// and values round to whole numbers as AE keeps them.
    #[test]
    fn interpolated_numbers_read_as_ae_reads_them() {
        let (a, mut b) = (ChannelRange::default(), ChannelRange::default());
        b.ranges[0][1] = 15;
        b.values[0] = [45.0, 0.0, 0.0];
        let (Value::FloatList(a), Value::FloatList(b)) = (a.to_value(), b.to_value()) else {
            unreachable!()
        };
        let half: Vec<f64> = a.iter().zip(&b).map(|(x, y)| x + (y - x) * 0.5).collect();
        let c = ChannelRange::from_value(Some(&Value::FloatList(half))).unwrap();
        assert_eq!(c.ranges[0][1], 180);
        assert_eq!(c.values[0][0], 23.0);
    }
}

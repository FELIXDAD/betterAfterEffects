//! Levels (`ADBE Easy Levels2`) as AE 26.2 renders it.
//!
//! AE keeps RGB's, Red's, Green's, Blue's and Alpha's settings (input black,
//! input white, gamma, output black, output white) in the Histogram data
//! (`param 2`: big-endian floats, five per channel from byte 8); the five
//! controls show the channel Channel selects, so they stand for that one.
//! Red, Green and Blue apply before RGB; Alpha to the alpha.
//!
//! BAE keeps the data as 25 numbers (the five settings of RGB, Red, Green,
//! Blue, Alpha) so that it animates as AE's does, linearly per number. While
//! the data is keyframed it gives every channel's settings, the shown one
//! included (Effect Controls edits it then); otherwise the five controls give
//! the shown channel's, as before.
use super::{PixelCode, STORED};
use crate::catalog::DefBuilder;
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect};
use bae_model::{EffectDef, ParamKind, Value};
use bae_plugin::declarative::{PixelFunction, render_chain};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError};

pub(super) static CODE: PixelCode = PixelCode {
    source: &[STORED, bae_gpu::wgsl!("levels.wgsl")],
    uniform: "Levels",
    function: "levels",
    bytes: 16 + 10 * 16 + 16,
};

pub(crate) const DEFAULT: [f64; 5] = [0.0, 1.0, 1.0, 0.0, 1.0];
/// Where the channels' settings start in the Histogram data.
const FIRST: usize = 8;

/// The five channels' settings (RGB, Red, Green, Blue, Alpha) in AE's
/// Histogram data; defaults where there is none.
pub fn channels(data: Option<&[u8]>) -> [[f64; 5]; 5] {
    std::array::from_fn(|c| {
        std::array::from_fn(|i| {
            let at = FIRST + c * 20 + i * 4;
            data.and_then(|d| d.get(at..at + 4))
                .map_or(DEFAULT[i], |b| {
                    f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                })
        })
    })
}

/// The five channels' settings in an instance's data: BAE's 25 numbers or
/// AE's bytes; defaults where there is none.
pub fn channels_in(data: Option<&Value>) -> [[f64; 5]; 5] {
    match data {
        Some(Value::FloatList(v)) => std::array::from_fn(|c| {
            std::array::from_fn(|i| v.get(c * 5 + i).copied().unwrap_or(DEFAULT[i]))
        }),
        Some(Value::Bytes(b)) => channels(Some(b)),
        _ => channels(None),
    }
}

/// Data as BAE keeps it (25 numbers) for these settings.
pub fn numbers(c: &[[f64; 5]; 5]) -> Value {
    Value::FloatList(c.iter().flatten().copied().collect())
}

/// `data` (numbers, AE's bytes or none) as numbers with `values` as channel
/// `c`'s settings.
pub fn with_channel(data: Option<&Value>, c: usize, values: &[f64]) -> Value {
    let mut all = channels_in(data);
    for (i, v) in values.iter().take(5).enumerate() {
        all[c.min(4)][i] = *v;
    }
    numbers(&all)
}

#[derive(Debug)]
pub(crate) struct Levels {
    pub def: EffectDef,
    in_chain: PixelFunction,
}

impl Levels {
    pub fn new() -> (Self, Vec<(u32, String)>) {
        let value = |b: DefBuilder, id, name, zh, default| {
            b.slider(
                id,
                name,
                zh,
                default,
                [-10000.0, 10000.0],
                [0.0, 1.0],
                3,
                "none",
            )
        };
        let mut b = DefBuilder::new("ADBE Easy Levels2", "Levels", "Color Correction").popup(
            1,
            "Channel:",
            "通道:",
            1,
            &["RGB", "Red", "Green", "Blue", "Alpha"],
        );
        b.push(
            2,
            "Histogram",
            "直方图",
            ParamKind::ArbitraryData,
            Some(numbers(&[DEFAULT; 5])),
        );
        b = value(b, 3, "Input Black", "输入黑色", 0.0);
        b = value(b, 4, "Input White", "输入白色", 1.0);
        b = b.slider(
            5,
            "Gamma",
            "灰度系数",
            1.0,
            [0.0, 5.0],
            [0.0, 5.0],
            2,
            "none",
        );
        b = value(b, 6, "Output Black", "输出黑色", 0.0);
        b = value(b, 7, "Output White", "输出白色", 1.0);
        let clip = ["On", "Off", "Off for 32 bpc Color"];
        b = b
            .popup(8, "Clip To Output Black", "剪切以输出黑色", 3, &clip)
            .popup(9, "Clip To Output White", "剪切以输出白色", 3, &clip);
        let (mut def, zh) = b.build();
        for p in &mut def.params {
            // AE: the settings live in the Histogram data, which animates;
            // the controls do not.
            if (3..=7).contains(&p.id) {
                p.flags.cannot_animate = true;
                p.flags.cannot_time_vary = true;
            }
        }
        let of_chain = def.clone();
        let levels = Self {
            in_chain: CODE.in_chain(move |p| uniform(&of_chain, p)),
            def,
        };
        (levels, zh)
    }
}

impl Effect for Levels {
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
    // Whether the Histogram data is keyframed decides where the shown
    // channel's settings come from.
    fn parameter_keys(&self) -> bool {
        true
    }
    fn parameter_ids(&self) -> &'static [u32] {
        &[2]
    }
    /// Unless Alpha is set, or shown: its settings may be the controls'.
    fn keeps_opaque(&self, instance: &RenderEffect) -> bool {
        channels_in(instance.param(2))[4] == DEFAULT
            && matches!(instance.param(1), None | Some(Value::Int(1..=4)))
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

/// Every channel's settings: the Histogram data's, with the shown channel's
/// controls on top unless the data is keyframed.
pub(crate) fn at(p: &Params<'_>) -> [[f64; 5]; 5] {
    let mut c = channels_in(p.raw(2));
    if !p.p.parameter_keys.iter().any(|k| k.id == 2) {
        c[(p.popup(1).clamp(1, 5) - 1) as usize] = [p.f(3), p.f(4), p.f(5), p.f(6), p.f(7)];
    }
    c
}

impl TargetEffect for Levels {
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
    let (float, how) = (p.float, p.store());
    let p = Params::new(def, p);
    let c = at(&p);
    if c.iter().all(|v| *v == DEFAULT) {
        return None;
    }
    // Clip popups: 1 On, 2 Off, 3 Off for 32 bpc Color.
    let clips = |id| u32::from(p.popup(id) == 1 || (p.popup(id) == 3 && !float));
    let mut u = UniformWriter::with_size(CODE.bytes);
    u.u32(8, clips(8)).u32(12, clips(9)).u32(176, how as u32);
    for (ch, v) in c.iter().enumerate() {
        let v = v.map(|x| x as f32);
        u.f32s(16 + ch * 32, &v[..4]).f32(32 + ch * 32, v[4]);
    }
    Some(u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_written_where_it_is_read() {
        let data = with_channel(None, 1, &[0.0, 0.6, 1.0, 0.0, 1.0]);
        let c = channels_in(Some(&data));
        assert_eq!(c[1], [0.0, 0.6, 1.0, 0.0, 1.0]);
        assert_eq!(c[0], DEFAULT);
        // AE's bytes become numbers on the first edit.
        let mut bytes = vec![0u8; FIRST + 100];
        for (k, v) in [0.0f32, 0.5, 1.0, 0.0, 1.0]
            .iter()
            .cycle()
            .take(25)
            .enumerate()
        {
            bytes[FIRST + 4 * k..FIRST + 4 * k + 4].copy_from_slice(&v.to_be_bytes());
        }
        let edited = with_channel(Some(&Value::Bytes(bytes)), 4, &DEFAULT);
        assert_eq!(channels_in(Some(&edited))[2], [0.0, 0.5, 1.0, 0.0, 1.0]);
        assert_eq!(channels_in(Some(&edited))[4], DEFAULT);
    }
}

//! Levels (`ADBE Easy Levels2`) as AE 26.2 renders it.
//!
//! AE keeps RGB's, Red's, Green's, Blue's and Alpha's settings (input black,
//! input white, gamma, output black, output white) in the Histogram data
//! (`param 2`: big-endian floats, five per channel from byte 8); the five
//! controls show the channel Channel selects, so they stand for that one.
//! Red, Green and Blue apply before RGB; Alpha to the alpha.
use crate::catalog::DefBuilder;
use crate::gpu::UniformWriter;
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect};
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

pub(super) const UNIFORM_BYTES: usize = 16 + 10 * 16;

const DEFAULT: [f64; 5] = [0.0, 1.0, 1.0, 0.0, 1.0];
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

/// `data` with `values` as channel `c`'s settings (a new layout without data).
pub fn with_channel(data: Option<&[u8]>, c: usize, values: &[f64]) -> Vec<u8> {
    let mut out = match data {
        Some(d) if d.len() >= FIRST + 100 => d.to_vec(),
        _ => {
            let mut d = vec![0; FIRST + 100];
            for ch in 0..5 {
                for (i, v) in DEFAULT.iter().enumerate() {
                    let at = FIRST + ch * 20 + i * 4;
                    d[at..at + 4].copy_from_slice(&(*v as f32).to_be_bytes());
                }
            }
            d
        }
    };
    for (i, v) in values.iter().take(5).enumerate() {
        let at = FIRST + c.min(4) * 20 + i * 4;
        out[at..at + 4].copy_from_slice(&(*v as f32).to_be_bytes());
    }
    out
}

#[derive(Debug)]
pub(crate) struct Levels(pub EffectDef);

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
        b.push(2, "Histogram", "直方图", ParamKind::ArbitraryData, None);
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
            // AE: the settings live in the Histogram data, not animatable.
            if (2..=7).contains(&p.id) {
                p.flags.cannot_animate = true;
                p.flags.cannot_time_vary = true;
            }
        }
        (Self(def), zh)
    }
}

impl Effect for Levels {
    fn def(&self) -> &EffectDef {
        &self.0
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

impl TargetEffect for Levels {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let roi = roi.intersect(&input.rect);
        let float = p.float;
        let p = Params::new(&self.0, p);
        let data = match p.value(2) {
            Some(Value::Bytes(b)) => Some(b.as_slice()),
            _ => None,
        };
        let mut c = channels(data);
        c[(p.popup(1).clamp(1, 5) - 1) as usize] = [p.f(3), p.f(4), p.f(5), p.f(6), p.f(7)];
        if roi.is_empty() || c.iter().all(|v| *v == DEFAULT) {
            return Ok(input.clone());
        }
        let input = crate::common::premultiplied(target, input)?;
        let out = target.allocate(roi, input.pixel_scale)?;
        // Clip popups: 1 On, 2 Off, 3 Off for 32 bpc Color.
        let clips = |id| u32::from(p.popup(id) == 1 || (p.popup(id) == 3 && !float));
        let mut u = UniformWriter::with_size(UNIFORM_BYTES);
        u.i32s(0, &[roi.x0 - input.rect.x0, roi.y0 - input.rect.y0])
            .u32(8, clips(8))
            .u32(12, clips(9));
        let dx12 = target.gpu().adapter_info().backend == bae_gpu::wgpu::Backend::Dx12;
        for (ch, v) in c.iter().enumerate() {
            let v = v.map(|x| x as f32);
            u.f32s(16 + ch * 32, &v[..4])
                .f32(32 + ch * 32, v[4])
                .u32(36 + ch * 32, u32::from(dx12 && v[3] > v[4]));
        }
        super::dispatch(target, "levels", &u, &[&input], &out, roi.size())?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_written_where_it_is_read() {
        let data = with_channel(None, 1, &[0.0, 0.6, 1.0, 0.0, 1.0]);
        let c = channels(Some(&data));
        assert_eq!(c[1], [0.0, f64::from(0.6f32), 1.0, 0.0, 1.0]);
        assert_eq!(c[0], DEFAULT);
    }
}

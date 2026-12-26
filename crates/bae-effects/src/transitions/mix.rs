//! The dissolves and dips: how much of either picture there is, everywhere alike. All of it as
//! Premiere 26 does it, to a level of 255 (every second frame of 25, any grey over any other).

use std::f64::consts::PI;
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::effect::TransitionSides;
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderError};

use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::EffectTarget;

const WGSL: bae_gpu::Wgsl = crate::wgsl!("mix.wgsl");
const LABEL: &str = "bae.effects.transition_mix";
const UNIFORM: u32 = 128;

/// How much there is of what.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mix {
    pub goes: f64,
    pub comes: f64,
    /// Black or white, and how much of it.
    pub color: (f64, f64),
    /// Where that is: as far as the one that goes covers the frame, the one that comes, and
    /// everywhere; so much of each.
    pub there: [f64; 3],
    pub what: What,
}

/// What is mixed (the numbers are the shader's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum What {
    /// The numbers of the pictures.
    Numbers,
    /// Light, as video has it: 2.4.
    Light,
    /// Two that lie over each other, neither of them whole.
    Over,
    /// Two that are added; what one leaves free is added too.
    Added,
}

impl Mix {
    fn of(goes: f64, comes: f64, what: What) -> Self {
        Self {
            goes,
            comes,
            color: (0.0, 0.0),
            there: [0.0, 0.0, 1.0],
            what,
        }
    }

    /// Evenly from the one to the other.
    pub fn dissolve(p: f64) -> Self {
        Self::of(1.0 - p, p, What::Numbers)
    }

    /// The same in light.
    pub fn film(p: f64) -> Self {
        Self::of(1.0 - p, p, What::Light)
    }

    /// The one that comes is all there in the middle, and the one that goes until then.
    pub fn add(p: f64) -> Self {
        let part = |x: f64| (2.0 * x).min(1.0);
        Self::of(part(1.0 - p), part(p), What::Added)
    }

    /// Without its corner. In between a little shows through, as in Premiere.
    pub fn add_softly(p: f64) -> Self {
        let part = |x: f64| (2.0 - x) * x;
        Self::of(part(1.0 - p), part(p), What::Over)
    }

    /// Down to `color` by the middle and up again. All of the frame is of that colour then,
    /// where the pictures are and where they are not.
    pub fn dip(p: f64, color: f64) -> Self {
        let part = (1.0 - 2.0 * p).abs();
        let (goes, comes) = if p < 0.5 { (part, 0.0) } else { (0.0, part) };
        Self {
            color: (color, 1.0 - part),
            ..Self::of(goes, comes, What::Numbers)
        }
    }

    /// In light, slowly at the ends, and only where the pictures are. In between, for `time` of
    /// the way, the one becomes the other; where there is only one, that is from or to nothing,
    /// at the end where it is not, and its own way is the whole of it.
    pub fn dip_softly(p: f64, color: f64, time: f64, sides: TransitionSides) -> Self {
        let time = time.max(1e-6);
        let (part, over) = match sides {
            TransitionSides::Both => ((PI * p).cos(), (p - 0.5) / time + 0.5),
            TransitionSides::Goes => ((PI * p / 2.0).cos(), (p - 1.0) / time + 1.0),
            TransitionSides::Comes => ((PI * p / 2.0).sin(), p / time),
        };
        let (part, over) = (part * part, over.clamp(0.0, 1.0));
        let over = over * over * (3.0 - 2.0 * over);
        Self {
            color: (color, 1.0 - part),
            there: [1.0 - over, over, 0.0],
            ..Self::of(part * (1.0 - over), part * over, What::Light)
        }
    }
}

/// The curve the newer transitions take from one end to the other, with `Ease In` and `Ease Out`
/// from 0 to 1: without either it is even. Measured, not known: within a thousandth of
/// Premiere's as they are (34 %), a hundredth at 100 %.
pub(super) fn ease(p: f64, ease_in: f64, ease_out: f64) -> f64 {
    let along = |e: f64| e * (0.8461 + e * (0.1757 - 0.1015 * e));
    let beyond = |e: f64| -0.0127 * (e / 0.2).min(1.0) * (1.0 - 0.4087 * e);
    let curve = |t: f64, a: f64, b: f64| {
        let s = 1.0 - t;
        3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t
    };
    let (a, b) = (ease_in.clamp(0.0, 1.0), ease_out.clamp(0.0, 1.0));
    if p <= 0.0 || p >= 1.0 || (a, b) == (0.0, 0.0) {
        return p.clamp(0.0, 1.0);
    }
    // It only ever goes on in time: halves find where.
    let (mut from, mut to) = (0.0, 1.0);
    for _ in 0..40 {
        let t = (from + to) / 2.0;
        match curve(t, along(a), 1.0 - along(b)) < p {
            true => from = t,
            false => to = t,
        }
    }
    curve(from, beyond(a), 1.0 - beyond(b)).clamp(0.0, 1.0)
}

pub(super) fn kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from("main"),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [crate::common::STORED, WGSL]
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(UNIFORM)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

/// `goes` and `comes` in texels.
pub(super) fn draw(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    [goes, comes]: [&GpuImage; 2],
    mix: Mix,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let kernel = kernel(&rt, target.format())?;
    let out = target.allocate(roi, 1.0)?;
    let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
    let mode = |image: &GpuImage| match image.alpha {
        ImageAlpha::Premultiplied => 0,
        ImageAlpha::Straight => 1,
        ImageAlpha::Opaque => 2,
    };
    let (color, rest) = mix.color;
    let mut w = UniformWriter::with_size(UNIFORM as usize);
    w.i32s(0, &rect(roi))
        .i32s(16, &rect(goes.rect))
        .i32s(32, &rect(comes.rect))
        .u32(48, goes.origin[0])
        .u32(52, goes.origin[1])
        .u32(56, comes.origin[0])
        .u32(60, comes.origin[1])
        .u32(64, mode(goes))
        .u32(68, mode(comes))
        .u32(72, params.store() as u32)
        .u32(76, mix.what as u32)
        .f32s(80, &[mix.goes, mix.comes].map(|v| v as f32))
        .f32s(96, &[color, color, color, rest].map(|v| v as f32))
        .f32s(112, &mix.there.map(|v| v as f32));
    let offset = gpu::push_uniform(&rt, &w);
    let resources = [
        Resource::Uniform,
        Resource::View(&goes.view),
        Resource::View(&comes.view),
        Resource::View(&out.view),
    ];
    let group = rt.bind_group(&kernel, &resources);
    gpu::dispatch(
        target.compute_pass(),
        &kernel,
        &group,
        &[offset],
        roi.size(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Premiere 26's Cross Dissolve at frames 2, 6, 10, 14, 18 and 22 of 25.
    #[test]
    fn the_curve_is_premieres() {
        let shown = [0.0174, 0.1513, 0.3568, 0.5864, 0.8017, 0.9592];
        for (i, want) in shown.into_iter().enumerate() {
            let got = ease((4 * i + 2) as f64 / 25.0, 0.34, 0.34);
            assert!((got - want).abs() < 0.0015, "{i}: {got}, not {want}");
        }
        for p in [0.0, 0.08, 0.5, 1.0] {
            assert_eq!(ease(p, 0.0, 0.0), p);
            assert!((ease(p, 1.0, 1.0) + ease(1.0 - p, 1.0, 1.0) - 1.0).abs() < 1e-9);
        }
    }

    /// Its Dip to Black at frames 6, 12 and 16, its Additive Dissolve at 6, 12 and 18: how much
    /// of either picture.
    #[test]
    fn the_parts_are_premieres() {
        let near = |got: [f64; 2], want: [f64; 2]| {
            let off = (got[0] - want[0]).abs().max((got[1] - want[1]).abs());
            assert!(off < 0.004, "{got:?}, not {want:?}");
        };
        for (k, want) in [
            (6.0, [0.5316, 0.0]),
            (12.0, [0.0031, 0.0009]),
            (16.0, [0.0, 0.181]),
        ] {
            let m = Mix::dip_softly(k / 25.0, 0.0, 0.1, TransitionSides::Both);
            near([m.goes, m.comes], want);
        }
        for (k, want) in [
            (6.0, [0.9955, 0.253]),
            (12.0, [0.8321, 0.7649]),
            (18.0, [0.3352, 0.9888]),
        ] {
            let m = Mix::add_softly(ease(k / 25.0, 0.4, 0.4));
            // (Seen by itself: as much as there is of either is what is taken for whole.)
            let there = 1.0 - (1.0 - m.goes) * (1.0 - m.comes);
            near([m.goes / there, m.comes / there], want);
        }
    }
}

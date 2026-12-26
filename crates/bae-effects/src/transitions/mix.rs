//! The dissolves and dips: how much of either picture there is, everywhere alike. All of it as
//! Premiere 26 does it, to a level of 255 (every second frame of 25, any grey over any other).

use std::f64::consts::PI;
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::effect::TransitionSides;
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderError};

use crate::blur::{self, Edge, Shape};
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
    /// A colour, and how much of it.
    pub color: (Tone, f64),
    /// Where that is: as far as the one that goes covers the frame, the one that comes, and
    /// everywhere; so much of each.
    pub there: [f64; 3],
    pub what: What,
}

/// What the pictures go down to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tone {
    Grey(f64),
    Rgb([f64; 3]),
    /// What the picture that comes is on the whole (or the one there is).
    OfPicture,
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
    /// The lighter of the two.
    Lighter,
    /// Light, of pictures that are light already.
    Lit,
}

impl Mix {
    fn of(goes: f64, comes: f64, what: What) -> Self {
        Self {
            goes,
            comes,
            color: (Tone::Grey(0.0), 0.0),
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

    /// The lighter of the two from the first frame on, as Premiere has it.
    pub fn lighter() -> Self {
        Self::of(1.0, 1.0, What::Lighter)
    }

    /// In light, for `time` around the middle, of pictures that are light ([`in_light`]).
    pub fn short(p: f64, time: f64) -> Self {
        let t = ((p - 0.5) / time.max(1e-6) + 0.5).clamp(0.0, 1.0);
        let over = t * t * (3.0 - 2.0 * t);
        Self::of(1.0 - over, over, What::Lit)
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
    pub fn dip(p: f64, grey: f64) -> Self {
        let part = (1.0 - 2.0 * p).abs();
        let (goes, comes) = if p < 0.5 { (part, 0.0) } else { (0.0, part) };
        Self {
            color: (Tone::Grey(grey), 1.0 - part),
            ..Self::of(goes, comes, What::Numbers)
        }
    }

    /// In light, slowly at the ends, and only where the pictures are. In between, for `time` of
    /// the way, the one becomes the other; where there is only one, that is from or to nothing,
    /// at the end where it is not, and its own way is the whole of it.
    pub fn dip_softly(p: f64, color: Tone, time: f64, sides: TransitionSides) -> Self {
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
                (4, Binding::Texture),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn average_kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(LABEL),
        entry: Arc::from("average"),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let name = crate::blur::format_name(format)?;
        Ok(KernelSource {
            label: LABEL,
            wgsl: crate::wgsl!("average.wgsl").replace("WORKING_FORMAT", name),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(48)),
                (1, Binding::Texture),
                (2, Binding::Storage(format)),
            ],
            workgroup: [1, 1, 1],
        })
    })
}

/// One pixel with the colour of `image`, in light.
fn average(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    frame: IRect,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let kernel = average_kernel(&rt, target.format())?;
    let out = target.allocate(IRect::from_size(1, 1), 1.0)?;
    let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
    let mut w = UniformWriter::with_size(48);
    w.i32s(0, &rect(image.rect))
        .u32(16, image.origin[0])
        .u32(20, image.origin[1])
        .u32(24, alpha_of(image))
        .f32s(32, &rect(frame).map(|v| v as f32));
    let offset = gpu::push_uniform(&rt, &w);
    let resources = [
        Resource::Uniform,
        Resource::View(&image.view),
        Resource::View(&out.view),
    ];
    let group = rt.bind_group(&kernel, &resources);
    gpu::dispatch(target.compute_pass(), &kernel, &group, &[offset], [1, 1]);
    Ok(out)
}

/// A picture's alpha in the shaders.
fn alpha_of(image: &GpuImage) -> u32 {
    match image.alpha {
        ImageAlpha::Premultiplied => 0,
        ImageAlpha::Straight => 1,
        ImageAlpha::Opaque => 2,
    }
}

/// What a blur in light reads.
const LIGHT: blur::Pixels = blur::Pixels {
    name: "bae.effects/transition-light",
    first: true,
    alone: false,
    wgsl: &[bae_gpu::Wgsl::plain(
        "
fn first(c: vec4<f32>) -> vec4<f32> {
    if !FIRST || c.a <= 0.0 { return c; }
    return vec4<f32>(pow(max(c.rgb / c.a, vec3<f32>(0.0)), vec3<f32>(2.4)) * c.a, c.a);
}
fn last(p: vec2<i32>, c: vec4<f32>) -> vec4<f32> { return c; }
",
    )],
};

/// `image` as light, blurred by `sigma` pixels each way; its edges go on.
pub(super) fn in_light(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    sigma: [f64; 2],
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    if image.rect.is_empty() {
        return Ok(image.clone());
    }
    let out = roi.intersect(&image.rect);
    let plan = blur::plan_shape(Shape::Gaussian, image.rect, sigma, Edge::Repeat, out);
    plan.encode_between(target, image, &LIGHT, &[])
}

/// `goes` and `comes` in texels, in a `frame`.
pub(super) fn draw(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    [goes, comes]: [&GpuImage; 2],
    mix: Mix,
    frame: IRect,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let kernel = kernel(&rt, target.format())?;
    let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
    let (tone, rest) = mix.color;
    // (Where light is mixed the colour is one to look at.)
    let light = |v: f64| match mix.what {
        What::Light => v.max(0.0).powf(2.4),
        _ => v,
    };
    let color = match tone {
        Tone::Grey(v) => [light(v); 3],
        Tone::Rgb(rgb) => rgb.map(light),
        Tone::OfPicture => [0.0; 3],
    };
    let one = if comes.rect.is_empty() { goes } else { comes };
    let of_picture = match tone {
        Tone::OfPicture => Some(average(target, one, frame)?),
        _ => None,
    };
    let mut w = UniformWriter::with_size(UNIFORM as usize);
    w.i32s(0, &rect(roi))
        .i32s(16, &rect(goes.rect))
        .i32s(32, &rect(comes.rect))
        .u32(48, goes.origin[0])
        .u32(52, goes.origin[1])
        .u32(56, comes.origin[0])
        .u32(60, comes.origin[1])
        .u32(64, alpha_of(goes))
        .u32(68, alpha_of(comes))
        .u32(72, params.store() as u32)
        .u32(76, mix.what as u32)
        .f32s(80, &[mix.goes, mix.comes].map(|v| v as f32))
        .f32s(96, &color.map(|v| v as f32))
        .f32(108, rest as f32)
        .f32s(112, &mix.there.map(|v| v as f32))
        .f32(124, f32::from(u8::from(of_picture.is_some())));
    let out = target.allocate(roi, 1.0)?;
    let offset = gpu::push_uniform(&rt, &w);
    let resources = [
        Resource::Uniform,
        Resource::View(&goes.view),
        Resource::View(&comes.view),
        Resource::View(&out.view),
        Resource::View(of_picture.as_ref().map_or(&goes.view, |image| &image.view)),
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
            let m = Mix::dip_softly(k / 25.0, Tone::Grey(0.0), 0.1, TransitionSides::Both);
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

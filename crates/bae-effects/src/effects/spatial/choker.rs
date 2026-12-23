//! AE Matte Choker applies two blur/levels stages per iteration.
use super::pass::dispatch_to;
use crate::{
    Builtin, EffectTarget, TargetEffect, blur, catalog::DefBuilder, common, params::Params,
    rust_builtin,
};
use bae_model::EffectDef;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};
use std::sync::Arc;

#[derive(Debug)]
struct MatteChoker(EffectDef);

pub(crate) fn builtin() -> Builtin {
    let mut b = DefBuilder::new("ADBE Matte Choker", "Matte Choker", "Matte");
    for (id, en, zh, default, range, display) in [
        (
            1,
            "Geometric Softness 1",
            "几何柔和度 1",
            4.,
            [0., 100.],
            "pixels",
        ),
        (2, "Choke 1", "阻塞 1", 75., [-127., 127.], "none"),
        (
            3,
            "Gray Level Softness 1",
            "灰色阶柔和度 1",
            0.100006,
            [0., 1.],
            "percent",
        ),
        (
            4,
            "Geometric Softness 2",
            "几何柔和度 2",
            0.,
            [0., 100.],
            "pixels",
        ),
        (5, "Choke 2", "阻塞 2", 0., [-127., 127.], "none"),
        (
            6,
            "Gray Level Softness 2",
            "灰色阶柔和度 2",
            1.,
            [0., 1.],
            "percent",
        ),
    ] {
        b = b.slider(id, en, zh, default, range, range, 2, display);
    }
    let (def, zh) = b.int(7, "Iterations", "迭代", 1, [1, 100]).build();
    rust_builtin(
        (Arc::new(MatteChoker(def)), zh),
        "matte-choker",
        "遮罩阻塞工具",
        &["choke", "matte", "阻塞", "遮罩"],
    )
}

/// One of its two steps: soften the alpha, then its levels.
#[derive(Clone, Copy, PartialEq)]
struct Stage {
    /// Geometric Softness in render pixels.
    soft: f64,
    /// What becomes 0 and what 1.
    ends: [f64; 2],
}

impl Stage {
    const NONE: Stage = Stage {
        soft: 0.,
        ends: [0., 1.],
    };

    /// As AE 26.2.1: the levels' ramp is 2 × Gray Level Softness wide around 127 +
    /// Choke, and cut to what an alpha can be, so that at 100 % Choke does nothing.
    fn new(soft: f64, choke: f64, gray: f64) -> Self {
        let center = 127. + choke;
        let half = (255. * gray + 1e-6).floor().max(0.5);
        Stage {
            soft,
            ends: [
                (center - half).max(0.) / 255.,
                (center + half).min(255.) / 255.,
            ],
        }
    }

    /// Softness is the feather of AE's oldest effects, twice: small it is one curve,
    /// from here on three boxes.
    fn boxes(self) -> bool {
        self.soft >= 5.5
    }

    fn curve_reach(self) -> f64 {
        self.soft / 2. + 1.
    }

    fn reach(self) -> i32 {
        match self {
            s if s.soft <= 0. => 0,
            s if s.boxes() => 6 * (BOX * s.soft + 1.).ceil() as i32,
            s => 2 * (s.curve_reach().ceil() as i32 - 1),
        }
    }

    /// What a pixel gets from each distance when the curve goes over it twice.
    fn weights(self) -> [f32; 8] {
        let reach = self.curve_reach();
        let n = reach.ceil() as i32 - 1;
        let w = |k: i32| {
            let t = f64::from(k) / reach;
            ((-2.4 * t * t).exp() - (-2.4f64).exp()).max(0.)
        };
        let sum: f64 = (-n..=n).map(w).sum();
        std::array::from_fn(|d| {
            let twice =
                (-n..=n).map(|k| w(k) * w(d as i32 - k) * f64::from((d as i32 - k).abs() <= n));
            (twice.sum::<f64>() / (sum * sum)) as f32
        })
    }
}

/// Half a box, without the pixel in its middle, per pixel of softness.
const BOX: f64 = 0.185;

impl MatteChoker {
    fn stages(&self, p: &EffectParams<'_>) -> ([Stage; 2], i32) {
        let v = Params::new(&self.0, p);
        let stages =
            [1, 4].map(|id| Stage::new(v.f(id).max(0.) * p.scale, v.f(id + 1), v.f(id + 2)));
        (stages, v.f(7).round().clamp(1., 100.) as i32)
    }
}

impl Effect for MatteChoker {
    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        let (stages, iterations) = self.stages(p);
        let reach: i32 = stages.iter().map(|s| s.reach()).sum();
        if roi.is_empty() {
            return roi;
        }
        roi.inflate(reach * iterations)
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
impl TargetEffect for MatteChoker {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, p, input, roi, |target, input, roi| {
            self.encode_texels(target, p, input, roi)
        })
    }
}

impl MatteChoker {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let (stages, iterations) = self.stages(p);
        let read = self.input_roi(p, roi).intersect(&input.rect);
        if read.is_empty() || stages == [Stage::NONE; 2] {
            return Ok(input.clone());
        }
        // A straight picture has the colours of its transparent pixels: spreading
        // shows them.
        let straight = input.alpha == ImageAlpha::Straight && input.origin == [0; 2];
        let input = if straight {
            input.clone()
        } else {
            common::premultiplied(target, input)?
        };
        // `vertical` has what the steps so far came to.
        let mut horizontal = target.allocate(read, input.pixel_scale)?;
        let mut vertical = target.allocate(read, input.pixel_scale)?;
        let mut started = false;
        let stages = stages.into_iter().filter(|stage| *stage != Stage::NONE);
        for left in (0..iterations).rev() {
            let mut stages = stages.clone().peekable();
            while let Some(stage) = stages.next() {
                let last = left == 0 && stages.peek().is_none();
                let how = if last { p.store() } else { p.step() };
                let mut current = if started { &vertical } else { &input };
                let in_place = started && stage.soft <= 0.;
                started = true;
                let soft;
                let mut args = [[0.; 4]; 4];
                args[3][..2].copy_from_slice(&stage.ends.map(|e| e as f32));
                args[3][2] = f32::from(straight);
                if stage.boxes() {
                    let plan = |around| {
                        let r = [BOX * stage.soft; 2];
                        blur::plan_box(around, r, 3, blur::Edge::Repeat, read)
                    };
                    let once = plan(current.rect).encode(target, current)?;
                    soft = plan(read).encode(target, &once)?;
                    current = &soft;
                } else if stage.soft > 0. {
                    let w = stage.weights();
                    args[0][0] = stage.curve_reach() as f32;
                    args[1].copy_from_slice(&w[..4]);
                    args[2].copy_from_slice(&w[4..]);
                    let entry = "matte_choke";
                    dispatch_to(target, entry, current, &input, &horizontal, &args, p.step())?;
                    current = &horizontal;
                }
                args[0][1] = 1.;
                args[0][2] = 1.;
                dispatch_to(
                    target,
                    "matte_choke",
                    current,
                    &input,
                    if in_place { &horizontal } else { &vertical },
                    &args,
                    how,
                )?;
                if in_place {
                    std::mem::swap(&mut horizontal, &mut vertical);
                }
            }
        }
        Ok(vertical)
    }
}

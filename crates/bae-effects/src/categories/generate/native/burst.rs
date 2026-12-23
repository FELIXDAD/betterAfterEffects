//! CC Light Burst 2.5: every pixel is the average of the layer on the way to the
//! light, brighter the longer that way is for its distance.
use super::*;

pub(super) struct LightBurst {
    pub(super) def: EffectDef,
}
pub(super) const PASS: Pass = Pass {
    label: "bae.effects.light-burst",
    shader: bae_gpu::wgsl!("burst.wgsl"),
    bytes: 160,
    filtered: true,
};

/// Samples on a way of one pixel (AE's plug-in takes `floor(0.71 · way) + 2`).
const SAMPLES: f64 = 0.71;
/// More samples than these go in two passes.
const DIRECT: f64 = 96.;

/// Which part of the way out of the light a pixel sees: it is at 1, the light at 0.
struct Reach {
    from: f64,
    to: f64,
}

impl Reach {
    fn of(v: Params<'_>) -> Self {
        let span = v.f(3) / 200.;
        if v.popup(4) == 3 {
            let half = span.abs() * 0.5;
            Self {
                from: 1. + half,
                to: 1. - half,
            }
        } else {
            Self {
                from: 1.,
                to: 1. - span,
            }
        }
    }
    fn low(&self) -> f64 {
        self.from.min(self.to)
    }
    fn high(&self) -> f64 {
        self.from.max(self.to)
    }
}

/// `rect` with its distances from `center` times `low` to `high`.
fn scaled(rect: IRect, center: [f64; 2], low: f64, high: f64) -> [f64; 4] {
    let side = |a: i32, b: i32, c: f64| {
        let at = [a, b].map(|x| [low, high].map(|s| c + (f64::from(x) - c) * s));
        let all = [at[0][0], at[0][1], at[1][0], at[1][1]];
        [
            all.into_iter().fold(f64::MAX, f64::min),
            all.into_iter().fold(f64::MIN, f64::max),
        ]
    };
    let [x0, x1] = side(rect.x0, rect.x1, center[0]);
    let [y0, y1] = side(rect.y0, rect.y1, center[1]);
    [x0, y0, x1, y1]
}

fn around(r: [f64; 4]) -> IRect {
    let most = f64::from(1 << 26);
    let at = |x: f64| x.clamp(-most, most);
    IRect::new(
        at(r[0]).floor() as i32,
        at(r[1]).floor() as i32,
        at(r[2]).ceil() as i32,
        at(r[3]).ceil() as i32,
    )
}

fn center(v: Params<'_>) -> [f64; 2] {
    point(v, 1).map(f64::from)
}

impl Effect for LightBurst {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            return roi;
        }
        let v = Params::new(&self.def, p);
        let reach = Reach::of(v);
        around(scaled(roi, center(v), reach.low(), reach.high()))
            .union(&roi)
            .inflate(2)
    }
    /// As far as something of the layer is seen, a tenth of its size at most.
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        let v = Params::new(&self.def, p);
        let reach = Reach::of(v);
        let most = input.size().map(|s| (f64::from(s) * 0.1).ceil() as i32);
        let limit = IRect::new(
            input.x0 - most[0],
            input.y0 - most[1],
            input.x1 + most[0],
            input.y1 + most[1],
        );
        if reach.low() < 0.1 {
            return limit;
        }
        let [x0, y0, x1, y1] = scaled(input, center(v), 1. / reach.high(), 1. / reach.low());
        IRect::new(x0.ceil() as i32, y0.ceil() as i32, x1 as i32, y1 as i32)
            .union(&input)
            .intersect(&limit)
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

impl TargetEffect for LightBurst {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let input = &crate::common::premultiplied(target, input)?;
        let layer = if p.layer_bounds.is_empty() {
            input.rect
        } else {
            image_grid::layer_rect(p)
        };
        let [width, height] = layer.size().map(f64::from);
        let light = center(v);
        let reach = Reach::of(v);
        // `(step, samples)` of the two passes, in the logarithm of the distance: a
        // sample of the second is what the first gathered over one of its steps.
        let far = [roi.x0, roi.x1]
            .into_iter()
            .flat_map(|x| [roi.y0, roi.y1].map(|y| [x, y]))
            .map(|[x, y]| (f64::from(x) - light[0]).hypot(f64::from(y) - light[1]))
            .fold(0., f64::max);
        let way = far * (reach.from - reach.to).abs();
        let split = (way * SAMPLES > DIRECT && reach.low() >= 0.1).then(|| {
            let turn = (reach.to / reach.from).ln();
            let samples = (far * turn.abs() * SAMPLES).sqrt().ceil().clamp(4., 64.);
            (turn / samples, samples)
        });
        let uniforms = |pass: f64, step: f64, samples: f64, store: u32| {
            let mut u = UniformWriter::with_size(PASS.bytes as usize);
            u.f32s(80, &light.map(|x| x as f32))
                .f32(88, (v.f(2) * 0.01) as f32)
                .f32(92, width.hypot(height).max(1.) as f32)
                .f32s(
                    96,
                    &[
                        reach.from as f32,
                        reach.to as f32,
                        v.popup(4) as f32,
                        v.f(3).abs() as f32,
                    ],
                )
                .f32s(112, &color(v, 7))
                .f32s(
                    128,
                    &[
                        f32::from(v.b(6)),
                        pass as f32,
                        f32::from(v.b(5) && pass != 2.),
                        store as f32,
                    ],
                )
                .f32s(144, &[step as f32, samples as f32, 0., 0.]);
            u
        };
        let store = p.store() as u32;
        let all = bae_render::Store::All as u32;
        let Some((step, samples)) = split else {
            return PASS.encode(target, p, [input, input], roi, uniforms(0., 0., 0., store));
        };
        // Where the first pass finds something, of what the second looks at.
        let once = step.exp();
        let some = around(scaled(
            input.rect,
            light,
            once.min(1. / once),
            once.max(1. / once),
        ));
        let seen = around(scaled(roi, light, reach.low(), reach.high()));
        let region = some.inflate(2).intersect(&seen.inflate(3));
        if region.is_empty() {
            return PASS.encode(target, p, [input, input], roi, uniforms(0., 0., 0., store));
        }
        let first = PASS.encode(
            target,
            p,
            [input, input],
            region,
            uniforms(1., step, samples, all),
        )?;
        PASS.encode(
            target,
            p,
            [&first, &first],
            roi,
            uniforms(2., step, samples, store),
        )
    }
}

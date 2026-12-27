//! The wipes and the push that Premiere makes since 26, as they are when they are new and with
//! what most of their settings do: measured in 26.0.2, one setting at a time.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderError, Store};
use glam::{DVec2, IVec2, dvec2};

use super::mix::ease;
use crate::blur::{self, Edge, Shape};
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::EffectTarget;

const WGSL: bae_gpu::Wgsl = crate::wgsl!("newer.wgsl");
const LABEL: &str = "bae.effects.transition_newer";
const UNIFORM: u32 = 160;

/// Along what the edge of a wipe goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Along {
    Line,
    Clock,
    Round,
}

/// A soft edge that goes over the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wipe {
    pub along: Along,
    /// In degrees, clockwise: 0 goes up, or begins at the top.
    pub angle: f64,
    /// From 0 to 1 in the frame.
    pub center: DVec2,
    pub backwards: bool,
    pub from_both_ends: bool,
    pub count: f64,
    /// Of the way of one edge.
    pub feather: f64,
    /// Of a round one: 1 a circle, 0 a box.
    pub round: f64,
    /// Of a round one: 0 is even, 1 as if one went into a tube.
    pub depth: f64,
    /// How far it is.
    pub at: f64,
}

/// Which way the pictures go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Push {
    /// 0 up, 1 down, 2 left, 3 right.
    pub to: i64,
    /// 0 both, 1 only the one that comes, over the other; 2 only the one that goes.
    pub slides: i64,
    /// How often both pass before the one that comes stays.
    pub rolls: f64,
    /// How wide in a frame 180 high ([`by_height`]), at even speed.
    pub blur: f64,
    /// How far it is, and how fast.
    pub at: f64,
    pub speed: f64,
}

/// How much wider the blurs of these are in a frame `height` high than in one of 180 (which
/// Premiere was asked for): those of its new effects go by the height, and two lines more.
pub(super) fn by_height(height: f64) -> f64 {
    (height + 2.0) / 182.0
}

/// How far a transition is on its curve, and how fast: 1 where it is even.
pub(super) fn eased(p: f64, ease_in: f64, ease_out: f64) -> (f64, f64) {
    let of = |p: f64| ease(p.clamp(0.0, 1.0), ease_in, ease_out);
    let (a, b) = ((p - 0.005).max(0.0), (p + 0.005).min(1.0));
    (of(p), (of(b) - of(a)) / (b - a))
}

/// What the shader is told after where the pictures are (`Newer` there).
struct Told {
    kind: u32,
    /// `edge`, `along`, `form`, `moved`, `blur`.
    numbers: [[f64; 4]; 5],
}

fn on(yes: bool) -> f64 {
    f64::from(u8::from(yes))
}

impl Wipe {
    fn told(self, corner: DVec2, size: DVec2) -> Told {
        let center = self.center * size;
        // (All of it is a pixel larger on every side.)
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .map(|(x, y)| dvec2(x, y) * (size + 2.0) - 1.0 - center);
        let angle = self.angle.to_radians();
        let to = dvec2(angle.sin(), -angle.cos());
        let farthest = |of: &dyn Fn(DVec2) -> f64| corners.map(of).into_iter().fold(0.0, f64::max);
        let (kind, way, long) = match self.along {
            Along::Line => (0, to, 2.0 * farthest(&|c| c.dot(to).abs())),
            Along::Clock => (1, dvec2(self.angle / 360.0, 0.0), 1.0),
            Along::Round => {
                // (Of the frame as it is.)
                let far = farthest(&|c| (c + c.signum() * -1.0).length());
                (2, dvec2(self.angle / 360.0, 0.0), far)
            }
        };
        let feather = self.feather.max(0.0);
        let edge = self.at * (1.0 + feather) - feather / 2.0;
        // What of a box is no corner: such that its diagonal is between that of a box and that
        // of a circle.
        let diagonal = 1.0 / ((1.0 - self.round) / std::f64::consts::SQRT_2 + self.round);
        let corner_part = (std::f64::consts::SQRT_2 - diagonal) / (std::f64::consts::SQRT_2 - 1.0);
        let middle = corner + center;
        Told {
            kind,
            numbers: [
                [middle.x, middle.y, edge, feather],
                [way.x, way.y, long, self.count.max(1.0).floor()],
                [
                    10f64.powf(self.depth.clamp(0.0, 1.0)),
                    corner_part.clamp(0.0, 1.0),
                    on(self.backwards),
                    on(self.from_both_ends),
                ],
                [0.0; 4],
                [0.0; 4],
            ],
        }
    }
}

impl Push {
    /// Towards where it goes.
    fn way(self) -> DVec2 {
        match self.to {
            0 => -DVec2::Y,
            1 => DVec2::Y,
            3 => DVec2::X,
            _ => -DVec2::X,
        }
    }

    /// How wide its blur is, in pixels of a frame of `size`: as wide up and down as sideways.
    fn width(self, size: DVec2) -> f64 {
        by_height(size.y) * self.blur.max(0.0) * self.speed
    }

    /// Whether the two follow each other without a gap, both on the move.
    fn together(self) -> bool {
        self.slides == 0 || self.rolls >= 1.0
    }

    fn told(self, corner: DVec2, size: DVec2) -> Told {
        let to = self.way();
        let long = (size * to).length();
        let by = (long * self.at).round();
        let (goes, comes) = (to * by, to * (by - long));
        let rolls = self.rolls.max(0.0).floor();
        let goes = match rolls > 0.0 {
            true => to * (long * (2.0 * rolls + 1.0) * self.at).round(),
            false => goes,
        };
        let width = self.width(size);
        // (2.4 of its widths to either side; no more than 32 steps, no less than a pixel.)
        let far = 2.4 * width;
        let steps = if width < 0.3 {
            0.0
        } else {
            far.ceil().min(32.0)
        };
        let step = if steps > 0.0 {
            (far / steps).max(1.0)
        } else {
            0.0
        };
        Told {
            kind: 3,
            numbers: [
                [corner.x, corner.y, 0.0, 0.0],
                [size.x, size.y, 0.0, 0.0],
                [
                    on(self.slides != 1),
                    on(self.slides != 2),
                    on(rolls > 0.0),
                    0.0,
                ],
                [goes.x, goes.y, comes.x, comes.y],
                [
                    to.x * step,
                    to.y * step,
                    steps,
                    (step / width.max(1e-3)).powi(2),
                ],
            ],
        }
    }
}

/// One of the newer transitions at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Newer {
    Wipe(Wipe),
    Push(Push),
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

/// `goes` and `comes` in texels, in a `frame`.
pub(super) fn draw(
    target: &mut dyn EffectTarget,
    params: &EffectParams<'_>,
    pictures: [&GpuImage; 2],
    frame: IRect,
    what: Newer,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let [width, height] = frame.size().map(f64::from);
    let size = dvec2(width, height);
    match what {
        // One picture as wide as two goes on: drawn where it is, then blurred as one.
        Newer::Push(push) if push.together() && push.width(size) >= 0.3 => {
            // (The part of a Gaussian to 2.25 of its widths is as wide as that to 2.4 of a
            // slightly narrower one.)
            let width = 1.02 * push.width(size);
            let sigma = (push.way() * width).abs();
            let reach = (sigma * 4.0).ceil().as_ivec2() + sigma.ceil().as_ivec2().min(IVec2::ONE);
            let mut around = IRect {
                x0: roi.x0 - reach.x,
                y0: roi.y0 - reach.y,
                x1: roi.x1 + reach.x,
                y1: roi.y1 + reach.y,
            };
            if push.rolls < 1.0 {
                // (Beyond both there is nothing.)
                let by = (push.way() * (size * push.way()).length() * push.at).round();
                let back = by - push.way() * size;
                let (low, high) = (by.min(back).as_ivec2(), by.max(back).as_ivec2());
                around = around.intersect(&IRect {
                    x0: frame.x0 + low.x,
                    y0: frame.y0 + low.y,
                    x1: frame.x1 + high.x,
                    y1: frame.y1 + high.y,
                });
            }
            let sharp = Newer::Push(Push { blur: 0.0, ..push });
            let one = drawn(target, Store::All, pictures, frame, sharp, around)?;
            let sigma = sigma.to_array();
            blur::plan_shape(Shape::ShortGaussian, one.rect, sigma, Edge::Repeat, roi)
                .in_linear_light(2.4)
                .stored(params.store())
                .encode(target, &one)
        }
        what => drawn(target, params.store(), pictures, frame, what, roi),
    }
}

fn drawn(
    target: &mut dyn EffectTarget,
    store: Store,
    [goes, comes]: [&GpuImage; 2],
    frame: IRect,
    what: Newer,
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
    let [width, height] = frame.size().map(f64::from);
    let (corner, size) = (
        dvec2(f64::from(frame.x0), f64::from(frame.y0)),
        dvec2(width, height),
    );
    let told = match what {
        Newer::Wipe(wipe) => wipe.told(corner, size),
        Newer::Push(push) => push.told(corner, size),
    };
    let numbers: Vec<_> = told.numbers.concat().iter().map(|v| *v as f32).collect();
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
        .u32(72, store as u32)
        .u32(76, told.kind)
        .f32s(80, &numbers);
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

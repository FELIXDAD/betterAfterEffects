//! The transitions of Premiere's own that move pictures or uncover one from the other: pushes,
//! slides, wipes, irises. Where a picture ends is on the pixel it is on in Premiere 26.0.2, for
//! every one of them, each direction it has and every second frame of 25 (at 320 × 180).

use std::f64::consts::TAU;
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderError};
use glam::{DVec2, dvec2};

use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::EffectTarget;

const WGSL: bae_gpu::Wgsl = crate::wgsl!("moves.wgsl");
const LABEL: &str = "bae.effects.transition_moves";
const UNIFORM: u32 = 160;

/// Where one comes from, as Premiere counts them (`Direction` in its projects).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Top,
    Right,
    Bottom,
    Left,
    TopRight,
    BottomRight,
    BottomLeft,
    TopLeft,
}

impl Side {
    /// Of the frame: 0 or 1 at an edge, the middle between.
    fn corner(self) -> DVec2 {
        match self {
            Side::Top => dvec2(0.5, 0.0),
            Side::Right => dvec2(1.0, 0.5),
            Side::Bottom => dvec2(0.5, 1.0),
            Side::Left => dvec2(0.0, 0.5),
            Side::TopRight => dvec2(1.0, 0.0),
            Side::BottomRight => dvec2(1.0, 1.0),
            Side::BottomLeft => dvec2(0.0, 1.0),
            Side::TopLeft => dvec2(0.0, 0.0),
        }
    }

    /// Clockwise from the top, in eighths of a turn.
    fn eighths(self) -> f64 {
        match self {
            Side::Top => 0.0,
            Side::TopRight => 1.0,
            Side::Right => 2.0,
            Side::BottomRight => 3.0,
            Side::Bottom => 4.0,
            Side::BottomLeft => 5.0,
            Side::Left => 6.0,
            Side::TopLeft => 7.0,
        }
    }

    fn sideways(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// How the one gives way to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Move {
    /// Both go on together.
    Push(Side),
    /// One comes in over the other.
    Slide(Side),
    Wipe(Side),
    /// Bands from both sides, in which the picture stays or comes along.
    Bands {
        sideways: bool,
        slide: bool,
    },
    Blinds {
        sideways: bool,
    },
    /// Two hands that part.
    Wedge(Side),
    /// One hand, clockwise.
    Clock(Side),
    /// One hand around a corner.
    Radial(Side),
    Box,
    Cross,
    Diamond,
    Round,
    /// A gap that opens in the middle.
    Doors {
        sideways: bool,
    },
    /// The same, and the halves go with it.
    Split {
        sideways: bool,
    },
    /// Four quarters that go to their corners.
    Quarters,
    /// A box from a corner.
    Inset(Side),
    /// The same quarters that go to the middle.
    Together,
    /// So many cells across and down, one after the other.
    Cells([u32; 2], Order),
    /// Two bars across and three down, every second row half a bar later.
    Staggered,
    /// A triangle from the middle of each edge.
    Points,
    /// Three diamonds beside each other.
    Shapes,
    Star,
    /// Eight hands, each clockwise to the next.
    Pinwheel,
    /// From the top, with an edge of blocks that is never the same.
    Ragged,
    /// Cells of its negative, more and more, and from half way on of the other one in their place.
    Inverted,
    /// The one that goes inside itself, a smaller one with every frame.
    Trails,
}

/// In which order cells come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Order {
    /// The white fields of a chessboard, then the black ones.
    Chess,
    /// Around, inwards.
    Spiral,
    /// There and back.
    ZigZag,
    Random,
}

/// The shapes of the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Kind {
    Box,
    Cross,
    Diamond,
    Disc,
    Line,
    Sector,
    Wedge,
    Bands,
    Blinds,
    Around,
    Cells,
    Staggered,
    Points,
    Shapes,
    Star,
    Pinwheel,
    Ragged,
    Inverted,
    Trails,
}

/// What the shader is told (`Moves` there).
#[derive(Clone, Copy, Debug)]
struct Shape {
    kind: Kind,
    shape: [f64; 4],
    middle: DVec2,
    round: [f64; 2],
    gone: DVec2,
    parts: [bool; 2],
    coming: DVec2,
}

impl Move {
    /// At `p` of the way, a `step` more with every frame; `counted` is that for those that count
    /// their frames ([`super::counted`]).
    fn shape(self, size: DVec2, p: f64, counted: f64, step: f64) -> Shape {
        let half = size / 2.0;
        let of = |kind, shape| Shape {
            kind,
            shape,
            middle: half,
            round: [0.0; 2],
            gone: DVec2::ZERO,
            parts: [false; 2],
            coming: DVec2::ZERO,
        };
        let boxed = |a: DVec2, b: DVec2| of(Kind::Box, [a.x, a.y, b.x, b.y]);
        // What an edge has uncovered of `length`, and the box that is.
        let uncovered = |from: Side, by: f64| match from {
            Side::Left => boxed(DVec2::ZERO, dvec2(by, size.y)),
            Side::Right => boxed(dvec2(size.x - by, 0.0), size),
            Side::Top => boxed(DVec2::ZERO, dvec2(size.x, by)),
            _ => boxed(dvec2(0.0, size.y - by), size),
        };
        let length = |sideways: bool| if sideways { size.x } else { size.y };
        // Towards where it goes.
        let ahead = |from: Side| {
            let c = from.corner();
            (dvec2(0.5, 0.5) - c) * 2.0
        };
        let hand = |eighths: f64, by: f64| {
            let a = (eighths / 8.0 + by) * TAU;
            dvec2(a.sin(), -a.cos())
        };
        let sector = |kind, middle, [a, b]: [DVec2; 2], wide: bool| Shape {
            middle,
            round: [f64::from(u8::from(wide)), 0.0],
            ..of(kind, [a.x, a.y, b.x, b.y])
        };
        match self {
            Move::Push(from) => {
                let whole = length(from.sideways());
                let by = (whole * p).round();
                Shape {
                    gone: ahead(from) * by,
                    coming: ahead(from) * (whole - by),
                    ..uncovered(from, by)
                }
            }
            Move::Slide(from) => {
                let whole = length(from.sideways());
                let by = (whole * counted).round();
                Shape {
                    coming: ahead(from) * (whole - by),
                    ..uncovered(from, by)
                }
            }
            Move::Wipe(from) if from.corner().x != 0.5 && from.corner().y != 0.5 => {
                // (At 45 degrees, whatever the frame.)
                let to = ahead(from);
                let start = from.corner() * size;
                let far = (size.x + size.y) * counted;
                let n = -to / std::f64::consts::SQRT_2;
                let back = far / std::f64::consts::SQRT_2;
                Shape {
                    round: [back + (half - start).dot(n), 0.0],
                    ..of(Kind::Line, [n.x, n.y, 0.0, 0.0])
                }
            }
            Move::Wipe(from) => uncovered(from, length(from.sideways()) * counted),
            Move::Bands { sideways, slide } => {
                let whole = length(sideways);
                let by = (whole * p).floor();
                let to = if sideways { DVec2::X } else { DVec2::Y };
                Shape {
                    coming: if slide {
                        to * (whole - by)
                    } else {
                        DVec2::ZERO
                    },
                    ..of(Kind::Bands, [f64::from(u8::from(sideways)), 7.0, by, 0.0])
                }
            }
            Move::Blinds { sideways } => {
                let each = (length(sideways) / 8.0).floor();
                let by = (each * p).floor();
                of(Kind::Blinds, [f64::from(u8::from(sideways)), 8.0, by, 0.0])
            }
            Move::Wedge(from) => {
                let (at, by) = (from.eighths(), p / 2.0);
                sector(Kind::Wedge, half, [hand(at, -by), hand(at, by)], p > 0.5)
            }
            Move::Clock(from) => {
                let at = from.eighths();
                sector(Kind::Sector, half, [hand(at, 0.0), hand(at, p)], p > 0.5)
            }
            Move::Radial(from) => {
                // The hand's end goes along the two far sides, evenly along each.
                let corner = from.corner();
                let next = |c: DVec2| dvec2(1.0 - c.y, c.x);
                let ends = [next(corner), next(next(corner)), next(next(next(corner)))];
                let (a, b, part) = match p < 0.5 {
                    true => (ends[0], ends[1], 2.0 * p),
                    false => (ends[1], ends[2], 2.0 * p - 1.0),
                };
                let away = |c: DVec2| ((c - corner) * size).normalize_or_zero();
                let to = away(a.lerp(b, part));
                sector(Kind::Sector, corner * size, [away(ends[0]), to], false)
            }
            Move::Box | Move::Cross => {
                let by = (half * p).round();
                let around = boxed(half - by, half + by);
                match self {
                    Move::Box => around,
                    _ => Shape {
                        kind: Kind::Cross,
                        ..around
                    },
                }
            }
            Move::Diamond => Shape {
                round: (1.0 / (size * p).max(DVec2::splat(1e-6))).to_array(),
                ..of(Kind::Diamond, [0.0; 4])
            },
            Move::Round => Shape {
                round: [p * (half + 1.0).length(), 0.0],
                ..of(Kind::Disc, [0.0; 4])
            },
            Move::Doors { sideways: true } => {
                let by = half.x * p;
                boxed(
                    dvec2((half.x - by).ceil(), 0.0),
                    dvec2((half.x + by).floor(), size.y),
                )
            }
            Move::Doors { sideways: false } => {
                let by = half.y * p;
                boxed(
                    dvec2(0.0, (half.y - by).floor()),
                    dvec2(size.x, (half.y + by).floor()),
                )
            }
            Move::Split { sideways } => {
                let to = if sideways { DVec2::X } else { DVec2::Y };
                let (by, rest) = (half * p * to, half * (DVec2::ONE - to));
                Shape {
                    gone: by,
                    parts: [sideways, !sideways],
                    ..boxed(half - by - rest, half + by + rest)
                }
            }
            Move::Quarters => {
                let by = half * p;
                Shape {
                    kind: Kind::Cross,
                    gone: by,
                    parts: [true; 2],
                    ..boxed(half - by, half + by)
                }
            }
            Move::Inset(from) => {
                let by = (size * p).floor();
                let first = from.corner() * (size - by);
                boxed(first, first + by)
            }
            Move::Together => {
                let by = whole(half * p);
                Shape {
                    kind: Kind::Around,
                    gone: -by,
                    parts: [true; 2],
                    ..boxed(by, size - by)
                }
            }
            Move::Cells(cells, order) => {
                let [across, down] = cells.map(f64::from);
                let some = match order {
                    Order::Random => p,
                    _ => (across * down * p + 1e-6).floor(),
                };
                of(Kind::Cells, [across, down, some, f64::from(order as u32)])
            }
            Move::Staggered => {
                // (It is there a frame before the end.)
                let p = (p / (1.0 - step).max(0.5)).min(1.0);
                let by = (size.x / 2.0 * p + 1e-6).floor();
                of(Kind::Staggered, [2.0, 3.0, by, 0.0])
            }
            Move::Points => of(Kind::Points, [p / 2.0, 0.0, 0.0, 0.0]),
            Move::Shapes => of(Kind::Shapes, [p, 3.0, 0.0, 0.0]),
            Move::Star if p >= 1.0 => boxed(DVec2::ZERO, size),
            Move::Star => of(Kind::Star, [half.x * p, 3.0 * half.x * p, 0.0, 0.0]),
            Move::Pinwheel => of(Kind::Pinwheel, [p, 8.0, 0.0, 0.0]),
            Move::Ragged => of(Kind::Ragged, [32.0, 24.0, (27.2 * p).floor(), p]),
            Move::Inverted => {
                let middle = middle_frame(step);
                let (part, second) = match p < middle - 1e-6 {
                    true => (p / middle, 0.0),
                    false => ((p - middle) / (1.0 - middle), 1.0),
                };
                of(Kind::Inverted, [20.0, 15.0, part, second])
            }
            Move::Trails => {
                let frames = if step > 0.0 { 1.0 / step } else { 25.0 };
                let (at, middle) = ((p * frames).round(), (frames / 2.0 + 1e-6).floor());
                let first = if at < middle {
                    0.0
                } else {
                    (at - middle).max(1.0)
                };
                of(Kind::Trails, [frames, first, at.min(middle), 0.0])
            }
        }
    }
}

/// To the pixel before, whatever is lost in counting.
pub(super) fn whole(at: DVec2) -> DVec2 {
    (at + 1e-6).floor()
}

/// The frame in the middle of a transition, from where some do something else.
pub(super) fn middle_frame(step: f64) -> f64 {
    match step > 0.0 {
        true => (0.5 / step + 1e-6).floor() * step,
        false => 0.5,
    }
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
    [goes, comes]: [&GpuImage; 2],
    frame: IRect,
    (how, p, counted, step): (Move, f64, f64, f64),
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
    let s = how.shape(dvec2(width, height), p, counted, step);
    let on = |yes: bool| f64::from(u8::from(yes));
    let corner = [f64::from(frame.x0), f64::from(frame.y0), width, height];
    let numbers = [
        corner,
        s.shape,
        [s.middle.x, s.middle.y, s.round[0], s.round[1]],
        [s.gone.x, s.gone.y, on(s.parts[0]), on(s.parts[1])],
        [s.coming.x, s.coming.y, 0.0, 0.0],
    ];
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
        .u32(76, s.kind as u32)
        .f32s(
            80,
            &numbers
                .concat()
                .iter()
                .map(|v| *v as f32)
                .collect::<Vec<_>>(),
        );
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

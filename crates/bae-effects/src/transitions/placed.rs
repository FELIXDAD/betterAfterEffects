//! The transitions of Premiere's own that stretch, turn or scatter one of the pictures or both.
//! Each is a few quadrilaterals ([`Piece`]) on top of what stays: where their corners are was
//! read from Premiere 26.0.2 for every second or third frame of 25 (at 320 × 180).

use std::f64::consts::TAU;
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderError};
use glam::{DVec2, dvec2};

use super::moves::{middle_frame, whole};
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::EffectTarget;

const WGSL: bae_gpu::Wgsl = crate::wgsl!("placed.wgsl");
const LABEL: &str = "bae.effects.transition_placed";
/// How many pieces there can be.
const PIECES: usize = 12;
const HEADER: u32 = 112;
const UNIFORM: u32 = HEADER + 48 * PIECES as u32;

/// What one of them does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placed {
    /// The one that comes grows from the left; the other makes room.
    CrossStretch,
    /// The same over the other.
    Stretch,
    /// It is far too wide when it begins.
    StretchIn,
    /// It opens from the middle, wider than the frame.
    StretchOver,
    /// It turns about its own axis: seen from the side it is only narrow.
    Spin,
    /// The same with one side nearer than the other.
    SpinAway,
    /// The one that goes turns once and is gone.
    TumbleAway,
    /// One goes to each side; half way they are on top of each other the other way round.
    Swap,
    /// It turns about its left edge, from behind or from before.
    SwingIn,
    SwingOut,
    /// Its halves turn about both edges.
    Doors,
    Zoom,
    /// Twelve parts of it grow, each in its own place.
    ZoomBoxes,
    /// The same, turning once.
    MultiSpin,
    /// Eight bars come from the left, the last one first.
    SlidingBoxes,
}

/// A part of a picture and where its corners go, around it from the top left.
#[derive(Clone, Copy, Debug)]
struct Piece {
    corners: [DVec2; 4],
    part: [DVec2; 2],
}

/// What there is to draw.
struct Drawn {
    /// 0 nothing, 1 the one that goes, 2 the one that comes.
    behind: u32,
    /// How much of the pieces there is.
    share: f64,
    /// The later ones on top; the first `goes` of them are of the one that goes.
    pieces: Vec<Piece>,
    goes: usize,
}

fn boxed(a: DVec2, b: DVec2) -> [DVec2; 4] {
    [a, dvec2(b.x, a.y), b, dvec2(a.x, b.y)]
}

impl Placed {
    /// At `p` of the way in a frame of `size`, a `step` more with every frame.
    fn drawn(self, size: DVec2, p: f64, step: f64) -> Drawn {
        let half = size / 2.0;
        let all = [DVec2::ZERO, size];
        let one = |corners| Piece { corners, part: all };
        // One piece, or more, of the one that comes over the other.
        let over = |pieces: Vec<Piece>| Drawn {
            behind: 1,
            share: 1.0,
            pieces,
            goes: 0,
        };
        // How far from facing us something that turns with its width is, seen from its height.
        let away = 1.0 - p * p;
        let edge = whole(size * p).x;
        // A picture of which one side is farther from us than the other.
        let leaning = |x: [f64; 2], y: [f64; 2]| {
            [
                dvec2(x[0], y[0]),
                dvec2(x[1], y[1]),
                dvec2(x[1], size.y - y[1]),
                dvec2(x[0], size.y - y[0]),
            ]
        };
        // Its parts, four across and three down, in their places.
        let parts = |corners: &dyn Fn(DVec2, DVec2) -> [DVec2; 4]| {
            let part = size / dvec2(4.0, 3.0);
            let places = (0..4).flat_map(|x| (0..3).map(move |y| dvec2(x as f64, y as f64)));
            let of = |at: DVec2| Piece {
                corners: corners((at + 0.5) * part, part / 2.0),
                part: [at * part, (at + 1.0) * part],
            };
            over(places.map(of).collect())
        };
        match self {
            Placed::CrossStretch => Drawn {
                behind: 0,
                share: 1.0,
                pieces: vec![
                    one(boxed(dvec2(edge, 0.0), size)),
                    one(boxed(DVec2::ZERO, dvec2(edge, size.y))),
                ],
                goes: 1,
            },
            Placed::Stretch => over(vec![one(boxed(DVec2::ZERO, dvec2(edge, size.y)))]),
            Placed::StretchIn => {
                let times = 7.0 / p.max(1e-3) - 6.0;
                let left = -size.x * (1.0 - p) * times;
                let corners = boxed(dvec2(left, 0.0), dvec2(left + size.x * times, size.y));
                Drawn {
                    share: (p / middle_frame(step)).min(1.0),
                    ..over(vec![one(corners)])
                }
            }
            Placed::StretchOver => {
                let wide = half.x * (5.0 - 4.0 * p);
                let [top, bottom] = [1.0 - p, 1.0 + p].map(|v| (half.y * v).round());
                let corners = boxed(dvec2(half.x - wide, top), dvec2(half.x + wide, bottom));
                over(vec![one(corners)])
            }
            Placed::Spin => {
                let wide = whole(half * p).x;
                let from = dvec2(half.x - wide, 0.0);
                over(vec![one(boxed(from, dvec2(half.x + wide, size.y)))])
            }
            Placed::Zoom => {
                let [a, b] = [1.0 - p, 1.0 + p].map(|v| whole(half * v));
                over(vec![one(boxed(a, b))])
            }
            Placed::SpinAway => {
                let wide = half.x * p;
                let near = size.y / 8.0 * away;
                let corners = leaning([half.x - wide, half.x + wide], [near, -near]);
                over(vec![one(corners)])
            }
            Placed::TumbleAway => {
                // Once around from the first frame to the last.
                let turn = ((p - step) / (1.0 - step).max(0.5)).clamp(0.0, 1.0);
                let facing = (4.0 * turn - 2.0).abs() - 1.0;
                let much = [1.0, 0.5, -0.25, -0.25][(turn * 4.0).min(3.0) as usize];
                let less = 1.0 - p;
                let lean = size.y / 4.0 * less * (1.0 - facing.abs()) * much;
                let (wide, top) = (half.x * less * facing, half.y * p);
                let corners = leaning([half.x - wide, half.x + wide], [top + lean, top - lean]);
                Drawn {
                    behind: 2,
                    share: 1.0,
                    pieces: vec![one(corners)],
                    goes: 1,
                }
            }
            Placed::Swap => {
                let first = p < middle_frame(step) - 1e-6;
                let by = whole(size * if first { p } else { 1.0 - p }).x;
                let shifted = |x: f64| one(boxed(dvec2(x, 0.0), dvec2(x + size.x, size.y)));
                match first {
                    // (A gap there may be shows what comes.)
                    false => Drawn {
                        behind: 2,
                        share: 1.0,
                        pieces: vec![shifted(-by), shifted(by)],
                        goes: 1,
                    },
                    // What goes is still on top: the other one is only where it is not.
                    true => {
                        let left = size.x - by;
                        let part = [dvec2(left - by, 0.0), dvec2(size.x - by, size.y)];
                        let corners = boxed(dvec2(left, 0.0), size);
                        Drawn {
                            behind: 0,
                            share: 1.0,
                            pieces: vec![shifted(-by), Piece { corners, part }],
                            goes: 1,
                        }
                    }
                }
            }
            Placed::SwingIn => {
                let far = (size.y / 4.0 * away).floor();
                over(vec![one(leaning([0.0, size.x * p], [0.0, far]))])
            }
            Placed::SwingOut => {
                let near = size.y * 7.0 / 16.0 * away;
                over(vec![one(leaning([0.0, size.x * p], [0.0, -near]))])
            }
            Placed::Doors => {
                let far = (size.y / 4.0 * away).ceil();
                let wide = half.x * p;
                over(vec![
                    Piece {
                        corners: leaning([0.0, wide], [0.0, far]),
                        part: [DVec2::ZERO, dvec2(half.x, size.y)],
                    },
                    Piece {
                        corners: leaning([size.x - wide, size.x], [far, 0.0]),
                        part: [dvec2(half.x, 0.0), size],
                    },
                ])
            }
            Placed::ZoomBoxes => parts(&|middle, half| {
                let by = whole(half * p);
                boxed(middle - by, middle + by)
            }),
            Placed::MultiSpin => parts(&|middle, half| {
                let turn = DVec2::from_angle(p * TAU);
                boxed(-half * p, half * p).map(|c| middle + turn.rotate(c))
            }),
            Placed::SlidingBoxes => {
                let bar = size.x / 8.0;
                let bars = (0..8).map(|i| {
                    let i = f64::from(i);
                    // They follow each other two of their widths apart.
                    let x = (15.0 * p - 1.0 - 2.0 * (7.0 - i)).min(i) * bar;
                    let x = whole(DVec2::splat(x)).x;
                    Piece {
                        corners: boxed(dvec2(x, 0.0), dvec2(x + bar, size.y)),
                        part: [dvec2(i * bar, 0.0), dvec2((i + 1.0) * bar, size.y)],
                    }
                });
                over(bars.collect())
            }
        }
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
                .replace("PIECES", &format!("{PIECES}u"))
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
    (how, p, step): (Placed, f64, f64),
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
    let drawn = how.drawn(dvec2(width, height), p, step);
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
        .u32(76, drawn.pieces.len() as u32)
        .f32s(
            80,
            &[
                frame.x0 as f32,
                frame.y0 as f32,
                drawn.behind as f32,
                drawn.share as f32,
            ],
        )
        .u32(96, drawn.goes as u32);
    for (i, piece) in drawn.pieces.iter().enumerate() {
        let numbers: Vec<_> = (piece.corners.iter().chain(&piece.part))
            .flat_map(|v| [v.x as f32, v.y as f32])
            .collect();
        w.f32s(HEADER as usize + 48 * i, &numbers);
    }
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

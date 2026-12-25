//! Fractal Noise and Turbulent Noise: octaves of a noise that interpolates
//! values at the points of a lattice, each octave's finer than the one before.
//!
//! A pixel reads four lattice values an octave (sixteen with Spline), each a
//! spline of four hashes, and up to thousands of pixels read the same ones.
//! So a first pass works out every value once, in one grid per octave, and the
//! pixels only read them.

mod definitions;

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError};
use glam::{DMat2, DVec2};

pub(crate) use definitions::options_zh;

use crate::effects::image_grid;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::{Builtin, EffectTarget, TargetEffect, rust_builtin};

pub(crate) fn builtins() -> [Builtin; 2] {
    let effect = |turbulent, (def, labels)| (Arc::new(Fractal { def, turbulent }) as _, labels);
    [
        rust_builtin(
            effect(false, definitions::fractal_noise()),
            "fractal-noise",
            "分形杂色",
            &["fractal", "noise", "分形杂色"],
        ),
        rust_builtin(
            effect(true, definitions::turbulent_noise()),
            "turbulent-noise",
            "湍流杂色",
            &["杂色和颗粒"],
        ),
    ]
}

struct Fractal {
    def: EffectDef,
    /// Turbulent Noise: gradient noise on a lattice in space (knots.wgsl), whose
    /// octaves smaller than a pixel are left out instead of faded.
    turbulent: bool,
}

/// The most octaves Complexity asks for, and lookups they make (the second is
/// what Smeary and Swirly smear by, Subscale's finer noise, and the finer noise
/// of Turbulent Noise's Cloudy to Threads; Subscale has a third), and one more for
/// the whole pixel.
const OCTAVES: usize = 20;
const GRIDS: usize = 3 * OCTAVES + 1;

const TABLE_AT: usize = 208;
const OCTAVES_AT: usize = 304;
const OCTAVE_BYTES: usize = 80;
const UNIFORM: usize = OCTAVES_AT + OCTAVE_BYTES * OCTAVES;
const PLANES_AT: usize = 32 + 16 * GRIDS;
const CELLS_UNIFORM: usize = PLANES_AT + 16 * GRIDS;
/// Invocations in a row of the first pass.
const ROW: u32 = 1024;

/// One octave: a pixel is at `matrix * pixel + origin` in its lattice.
#[derive(Clone, Copy, Default)]
struct Octave {
    matrix: DMat2,
    origin: DVec2,
    footprint: DVec2,
    weight: f64,
    /// Turbulent Noise: where in its lattice's third dimension.
    depth: f64,
    /// Its lookups' grids. The third is Subscale's four times as fine, where that is
    /// few values for the pixels that read them.
    grids: [Option<Grid>; 3],
}

/// The lattice values around one lookup of an octave.
#[derive(Clone, Copy)]
struct Grid {
    first: [i32; 2],
    row: i32,
    start: i32,
}

impl Grid {
    /// What the shader adds `cell.y * row + cell.x` to (it may wrap).
    fn base(self) -> i32 {
        let [x, y] = self.first;
        self.start
            .wrapping_sub(y.wrapping_mul(self.row))
            .wrapping_sub(x)
    }
}

/// How an octave of a fractal type counts: (centre, gain, k) of the sum.
/// Basic, Subscale and Threads: read off AE renders of one seed at complexity
/// 1 to 6 (weights 1.00, k 0.49-0.495 at every step); Rocky likewise. Turbulent
/// Noise's statistics-only types keep fitted values.
fn sum_params(fractal_type: i64, turbulent: bool) -> [f64; 3] {
    match fractal_type {
        1..=9 if turbulent => [0.5, 1.0, 0.5],
        17 if !turbulent => [0.5, 1.0, 0.5],
        20 if !turbulent => [0.0, 1.0, 0.5],
        14 => [0.5, 0.965, 0.468],
        15 => [0.178, 1.007, 0.620],
        16 => [3.308, 1.005, 0.575],
        18 => [0.579, 0.460, 0.033],
        19 => [0.774, 0.568, -0.062],
        20 => [0.0, 1.0, 0.494],
        _ => [0.5, 1.0, 0.494],
    }
}

/// The level Contrast scales about (AE 26.2.1, measured pixel by pixel at 100
/// and 200 %): 0 for the turbulent types, 1 for Smeary, Small Bumps and
/// Strings, 0.5 for the rest.
fn contrast_pivot(fractal_type: i64) -> f64 {
    match fractal_type {
        3 | 4 | 5 | 11 | 13 | 15 | 16 | 20 => 0.0,
        12 | 18 | 19 => 1.0,
        _ => 0.5,
    }
}

/// An octave's value from its noise n: with v = n within `range` as 0 to 1, or
/// its distance from the middle if `fold` (0 there, 1 at the ends), a cubic in
/// v over 1 + `falloff` v.
struct Shape {
    range: Option<[f32; 2]>,
    fold: bool,
    cubic: [f32; 4],
    falloff: f32,
}

fn shape(fractal_type: i64) -> Shape {
    let folded = |cubic, falloff| Shape {
        range: None,
        fold: true,
        cubic,
        falloff,
    };
    match fractal_type {
        3 => folded([0.0, 0.0, 1.0, 0.0], 0.0),
        4 => folded([0.0, 0.0, 3.0, -2.0], 0.0),
        5 | 12 => folded([0.0, 2.0, 0.0, 0.0], 1.0),
        11 | 13 => folded([0.0, 1.0, 0.0, 0.0], 0.0),
        _ => Shape {
            range: (fractal_type == 14).then_some([0.425, 0.575]),
            fold: false,
            cubic: if fractal_type == 14 {
                [0.25, 0.0, 1.5, -1.0]
            } else {
                [0.0, 1.0, 0.0, 0.0]
            },
            falloff: 0.0,
        },
    }
}

/// Fractal Noise's types of layered.wgsl: another lookup for the whole pixel.
fn layered(fractal_type: i64, turbulent: bool) -> bool {
    !turbulent && matches!(fractal_type, 15..=20)
}

/// Turbulent Noise's types matched in statistics only: the value at n = 0,
/// 0.05, .. 1, and what the finer noise adds to it.
fn table(fractal_type: i64, turbulent: bool) -> Option<(f32, [f32; 21])> {
    if !turbulent {
        return None;
    }
    // Measured pixel by pixel but for Threads and what the finer noise is:
    // with v how far n is from the middle, Cloudy is 1 - (1 - v) n, Terrain
    // four times 1 less that, Strings 1 - v.
    let of = |varies, f: fn(f32, f32) -> f32| {
        let values = std::array::from_fn(|i| {
            let n = i as f32 / 20.0;
            f(n, (2.0 * n - 1.0).abs())
        });
        Some((varies, values))
    };
    match fractal_type {
        15 => of(0.12, |n, v| 1.0 - (1.0 - v) * n),
        16 => of(-0.48, |n, v| 4.0 * (1.0 - v) * n),
        17 => of(24.0, |n, _| n),
        18 => of(0.6, |_, v| 0.3 + 0.55 * v),
        19 => of(0.001, |_, v| 1.0 - v),
        20 => of(0.9, |_, _| 0.2),
        _ => None,
    }
}

/// The second lookup of the types that have one.
struct Second {
    /// Its cells are finer by this, and shifted.
    finer: f64,
    shift: DVec2,
    /// How far it smears the first along x, and around.
    smear: [f32; 2],
}

fn second(fractal_type: i64, turbulent: bool) -> Option<Second> {
    let smears = |smear| Second {
        finer: 1.0,
        shift: DVec2::new(41.3, 17.9),
        smear,
    };
    // Subscale and Threads vary at a finer scale, the others at about the
    // octave's.
    let varies = |finer| Second {
        finer,
        shift: DVec2::new(23.1, 7.7),
        smear: [0.0; 2],
    };
    if layered(fractal_type, turbulent) {
        // `finer_noise` twice as fine: most of what Subscale mixes in.
        return (fractal_type == 17).then_some(Second {
            finer: 2.0,
            shift: DVec2::splat(FINER_APART - 0.5),
            smear: [0.0; 2],
        });
    }
    Some(match fractal_type {
        // Gradient noise is weaker and has to smear more.
        12 => smears([if turbulent { 1.2 } else { 0.6 }, 0.0]),
        13 => smears([0.0, if turbulent { 0.5 } else { 0.35 }]),
        15 => varies(0.65),
        16 => varies(0.4),
        17 | 20 => varies(1.786),
        18 => varies(1.0),
        19 => varies(1.35),
        _ => return None,
    })
}

/// How far apart the lattices of `finer_noise` are.
const FINER_APART: f64 = 131.0;

/// The one lookup more of `layered`: how much finer than the first octave, and
/// where. The smooth noise of Cloudy, Terrain and Subscale has the correlation of
/// a B-spline of points 1.03 times closer than the octave's.
fn extra(fractal_type: i64, turbulent: bool) -> Option<(f64, DVec2)> {
    match fractal_type {
        15..=17 if !turbulent => Some((1.03, DVec2::new(149.17, 83.27))),
        18 | 19 if !turbulent => Some((1.0, DVec2::new(149.17, 83.27))),
        _ => None,
    }
}

/// AE's rotation of a point about the origin, by minus `degrees`.
fn turn(degrees: f64) -> DMat2 {
    DMat2::from_angle(-degrees.to_radians())
}

/// The octaves of a frame, with their combined level.
struct Octaves {
    list: Vec<Octave>,
    /// The grid of the lookup that is not an octave's.
    extra: Option<Grid>,
    /// From one octave's lattice to the next's.
    step: DMat2,
    moves: f64,
    /// `x * combined + y`: normalisation, Invert, Contrast and Brightness.
    level: [f64; 2],
}

impl Fractal {
    /// A control within its range.
    fn number(&self, p: Params<'_>, id: u32) -> f64 {
        let v = p.f(id);
        match self.def.param(id).map(|p| &p.kind) {
            Some(bae_model::ParamKind::Slider {
                valid_min,
                valid_max,
                ..
            }) => v.clamp(*valid_min, *valid_max),
            _ => v,
        }
    }

    fn point(&self, p: Params<'_>, id: u32, layer: IRect) -> DVec2 {
        let at = self.def.param(id).and_then(|param| {
            // Its default is a fraction of the layer.
            p.render_point(param, [0.0; 2], layer.size().map(f64::from))
        });
        DVec2::from_array(at.unwrap_or_default()) / p.p.scale
    }

    fn octaves(&self, p: Params<'_>, layer: IRect) -> Octaves {
        let f = |id| self.number(p, id);
        let scale = p.p.scale;
        let kind = p.popup(1);
        // Cells in layer pixels: two thirds of Scale, or Scale.
        let size = if p.b(9) {
            DVec2::splat(f(10))
        } else {
            DVec2::new(f(11), f(12))
        } * if self.turbulent { 1.0 } else { 2.0 / 3.0 };
        let offset = self.point(p, 13, layer);
        let perspective = p.b(if self.turbulent { 27 } else { 31 });
        let (sub_rotation, sub_offset, centered) = if self.turbulent {
            (0.0, DVec2::ZERO, false)
        } else {
            (f(19), self.point(p, 20, layer) / size, p.b(21))
        };
        let finer = 100.0 / f(18);
        let step = turn(sub_rotation) * finer;
        let mut next = -(step * sub_offset);
        if self.turbulent {
            next = step * DVec2::new(31.0, 60.0);
        } else if !centered {
            next += DVec2::new(19.0, 37.0);
        }
        if perspective {
            next += offset / size * (finer - 1.0);
        }

        let to_cells = DMat2::from_diagonal(size.recip()) * turn(f(8));
        let origin = match (self.turbulent, kind) {
            // Block probes at scale 100 and 5 have the same subcell origin
            // across seeds.
            (false, _) => DVec2::new(0.663, 0.768),
            (true, 1) => DVec2::new(0.17, 0.27),
            (true, _) => DVec2::ZERO,
        };
        let mut o = Octave {
            matrix: to_cells * (1.0 / scale),
            origin: origin - to_cells * offset,
            // A turn is a lattice point; it moves Turbulence Factor times as
            // fast in each octave.
            depth: p.f(20) / 360.0 + 1.0,
            footprint: (size * scale).recip(),
            ..Octave::default()
        };
        let mut cell = size.max_element();
        let mut influence = 1.0;
        let mut list = Vec::new();
        for i in 0..OCTAVES {
            let left = f(15) - i as f64;
            // AE fades an octave out as its cells near the pixel: its weight
            // is its scale in percent less 1.25, at most 1 (measured from 16
            // to 0.4 px, equal width and height; the larger side is used here).
            let fade = if self.turbulent || i == 0 {
                1.0
            } else {
                (1.5 * cell - 1.25).clamp(0.0, 1.0)
            };
            if left <= 0.0
                || (fade == 0.0 && finer >= 1.0)
                || (self.turbulent && i > 0 && o.footprint.cmpge(DVec2::ONE).all())
            {
                break;
            }
            o.weight = influence * left.min(1.0) * fade;
            list.push(o);
            influence *= f(17) * 0.01;
            cell /= finer;
            o.footprint *= finer;
            o.matrix = step * o.matrix;
            o.origin = step * o.origin + next;
            if self.turbulent {
                o.depth *= f(22);
            }
        }

        // The types that screen or take the maximum use the weights as they are,
        // and so do those that multiply.
        let mut rest = 0.0;
        let layered = layered(kind, self.turbulent);
        if layered && matches!(kind, 18 | 19) {
            for o in &mut list {
                o.weight *= f(17) * 0.01;
            }
        }
        if !matches!(kind, 3 | 4 | 5 | 11 | 12 | 13)
            && !(layered && matches!(kind, 15 | 16 | 18 | 19))
        {
            let [center, gain, k] = sum_params(kind, self.turbulent);
            let total = 1.0 + k * list.iter().skip(1).map(|o| o.weight).sum::<f64>();
            for (i, o) in list.iter_mut().enumerate() {
                o.weight *= if i == 0 { 1.0 } else { gain } / total;
            }
            rest = center * (1.0 - list.iter().map(|o| o.weight).sum::<f64>());
        }
        let (sign, white) = if p.b(3) { (-1.0, 1.0) } else { (1.0, 0.0) };
        let contrast = f(4) * 0.01;
        let pivot = contrast_pivot(kind);
        Octaves {
            list,
            extra: None,
            step,
            // The types that change on their way.
            moves: if let 7..=9 = kind {
                0.5 * (kind - 6) as f64
            } else {
                0.0
            },
            // Contrast first, then Invert, then Brightness: for the types whose
            // contrast is not about 0.5 the order counts (AE 26.2.1, measured
            // pixel by pixel at 100 and 250 %, inverted and brighter).
            level: [
                sign * contrast,
                sign * ((rest - pivot) * contrast + pivot) + white + f(5) * 0.01,
            ],
        }
    }
}

impl Octaves {
    /// Lays out the lattice values the pixels of `roi` read, one grid a lookup;
    /// returns how many there are, or `None` to have each pixel work out its
    /// own: too many of them (cells smaller than a pixel), or coordinates past
    /// what the shader's `f32` can place in a cell.
    fn lay_out(
        &mut self,
        second: Option<Second>,
        extra: Option<(f64, DVec2)>,
        spline: bool,
        roi: IRect,
    ) -> Option<u64> {
        let subscale = second.is_some() && extra.is_some();
        let most = 2 * roi.area().max(4096);
        let [w, h] = roi.size().map(|n| f64::from(n) * 0.5);
        let center = DVec2::new(f64::from(roi.x0) + w, f64::from(roi.y0) + h);
        let mut total = 0;
        let mut add = |at: DVec2, reach: DVec2| {
            // Spline reads from one cell before to two after; the rest is
            // for rounding.
            let (lo, hi) = ((at - reach).floor() - 2.0, (at + reach).floor() + 3.0);
            if lo.abs().max(hi.abs()).max_element() >= f64::from(1 << 21) {
                return None;
            }
            let size = (hi - lo).as_u64vec2() + 1;
            let grid = Grid {
                first: lo.as_ivec2().to_array(),
                row: size.x as i32,
                start: total as i32,
            };
            total += size.x * size.y;
            (total <= most).then_some(grid)
        };
        if let (Some((k, shift)), Some(o)) = (extra, self.list.first()) {
            let reach = o.matrix.x_axis.abs() * w + o.matrix.y_axis.abs() * h;
            self.extra = Some(add((o.matrix * center + o.origin) * k + shift, reach * k)?);
        }
        let mut drift = 0.0;
        for o in &mut self.list {
            let reach = o.matrix.x_axis.abs() * w + o.matrix.y_axis.abs() * h + drift;
            let at = o.matrix * center + o.origin;
            // How far what smears the first lookup moves it: the noise is
            // within 0.75 of its mean.
            let smeared = second
                .as_ref()
                .map_or(0.0, |s| 0.75 * s.smear[0] + s.smear[1]);
            let first = (1.0, DVec2::ZERO, f64::from(smeared));
            let second = second.as_ref().map(|s| (s.finer, s.shift, 0.0));
            for (grid, lookup) in o.grids.iter_mut().zip([Some(first), second]) {
                let Some((k, shift, more)) = lookup else {
                    continue;
                };
                *grid = Some(add(at * k + shift, reach * k + more)?);
            }
            // The noise is within 0.75 of its mean.
            let moved = drift + 0.75 * self.moves;
            drift = moved * (self.step.x_axis.abs() + self.step.y_axis.abs()).max_element();
        }
        if subscale {
            for o in &mut self.list {
                let reach = 4.0 * (o.matrix.x_axis.abs() * w + o.matrix.y_axis.abs() * h);
                // One pixel in eleven reads them, and works out four values if they are
                // not there, sixteen with Spline.
                let few = roi.area() as f64 / if spline { 2.0 } else { 6.0 };
                if (2.0 * reach + 7.0).element_product() < few {
                    let at = 4.0 * (o.matrix * center + o.origin) + 2.0 * FINER_APART - 1.5;
                    o.grids[2] = Some(add(at, reach)?);
                }
            }
        }
        Some(total)
    }
}

impl Fractal {
    /// The ids of its Opacity and Blending Mode.
    fn blending(&self) -> (u32, u32) {
        if self.turbulent { (25, 26) } else { (29, 30) }
    }
}

impl Effect for Fractal {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    /// Unless it takes the layer's place.
    fn keeps_opaque(&self, instance: &RenderEffect) -> bool {
        let (_, mode) = self.blending();
        !matches!(instance.param(mode), Some(Value::Int(1)))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, roi)
    }
}

impl TargetEffect for Fractal {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let p = Params::new(&self.def, params);
        let grid = image_grid::grid_scale(params, input);
        let layer = if params.layer_bounds.is_empty() {
            image_grid::pixel_rect(input.rect, 1.0 / grid)
        } else {
            image_grid::layer_rect(params)
        };
        let kind = p.popup(1).clamp(1, 20);
        let mut octaves = self.octaves(p, layer);
        let extra = extra(kind, self.turbulent);
        let stored = octaves.lay_out(second(kind, self.turbulent), extra, p.popup(2) == 4, roi);

        let mut evolution = UniformWriter::with_size(CELLS_UNIFORM);
        self.write_evolution(p, &mut evolution, 0);
        evolution.u32(24, p.popup(2) as u32);
        let mut w = UniformWriter::with_size(UNIFORM);
        image_grid::image_coords(&mut w, 0, input, grid);
        w.i32s(32, &image_grid::rect4(roi));
        self.write_evolution(p, &mut w, 48);
        let (opacity, mode) = self.blending();
        let noise = p.popup(2);
        w.u32(64, noise as u32)
            .u32(68, match kind {
                3 | 4 | 5 | 12 | 13 => 1,
                11 => 2,
                _ => 0,
            })
            .u32(72, p.popup(6) as u32)
            // Its menu ends Hue, Saturation, Luminosity.
            .u32(76, match p.popup(mode) {
                21 => 22,
                mode => mode as u32,
            })
            .f32(80, octaves.moves as f32)
            .f32(84, (self.number(p, opacity) * 0.01) as f32)
            .u32(88, octaves.list.len() as u32)
            .u32(92, params.store() as u32)
            .f32s(96, &octaves.step.to_cols_array().map(|v| v as f32))
            .f32s(112, &octaves.level.map(|v| v as f32));
        let shape = shape(kind);
        let ramp = match shape.range {
            Some([lo, hi]) => [1.0 / (hi - lo), -lo / (hi - lo), 0.0, 1.0],
            None if shape.fold => [2.0, -1.0, -1e9, 1e9],
            None => [1.0, 0.0, -1e9, 1e9],
        };
        w.f32s(128, &ramp)
            .f32s(144, &shape.cubic)
            .f32s(160, &[if shape.fold { -1.0 } else { 1.0 }, shape.falloff]);
        let second = second(kind, self.turbulent);
        if let Some(second) = &second {
            w.f32s(120, &second.smear)
                .f32(172, second.finer as f32)
                .f32s(176, &second.shift.to_array().map(|v| v as f32));
        }
        w.u32(188, kind as u32);
        if let Some((finer, shift)) = extra {
            w.f32(172, finer as f32)
                .f32s(176, &shift.to_array().map(|v| v as f32));
        }
        if layered(kind, self.turbulent) {
            // By Noise Type: Block, Linear, Soft Linear, Spline.
            let steep = [0.6, 1.2, 0.9, 2.4][(noise.clamp(1, 4) - 1) as usize];
            w.f32(200, (steep * self.number(p, 17) * 0.01) as f32);
        }
        if let Some((varies, values)) = table(kind, self.turbulent) {
            // AE 26.2.1: Threads are as bright as Sub Influence is high, down to
            // black at 0, pixel by pixel and with one octave.
            let bright = if kind == 20 {
                self.number(p, 17) as f32 / 70.0
            } else {
                1.0
            };
            w.f32(168, varies * bright)
                .f32s(TABLE_AT, &values.map(|v| v * bright));
            w.f32(
                184,
                if self.turbulent && kind == 17 {
                    1.0
                } else {
                    0.0
                },
            );
        }
        let mut grids = 0;
        if let Some(grid) = octaves.extra {
            w.i32s(192, &[grid.base(), grid.row]);
            let [x, y] = grid.first;
            evolution.i32s(32, &[x, y, grid.row, grid.start]);
            grids = 1;
        }
        for (i, o) in octaves.list.iter().enumerate() {
            let at = OCTAVES_AT + OCTAVE_BYTES * i;
            w.f32s(at, &o.matrix.to_cols_array().map(|v| v as f32))
                .f32s(at + 16, &o.origin.to_array().map(|v| v as f32))
                .f32s(at + 24, &o.footprint.to_array().map(|v| v as f32))
                .f32(at + 48, o.weight as f32);
            let (plane, depth) = (o.depth.floor(), o.depth.rem_euclid(1.0) as f32);
            let plane = plane as i64 as i32;
            w.i32(at + 52, plane).f32(at + 56, depth);
            for (k, grid) in o.grids.iter().enumerate() {
                if let Some(grid) = grid {
                    w.i32s(at + [32, 40, 64][k], &[grid.base(), grid.row]);
                    let [x, y] = grid.first;
                    evolution.i32s(32 + 16 * grids, &[x, y, grid.row, grid.start]);
                    evolution.i32(PLANES_AT + 16 * grids, plane);
                    evolution.f32(PLANES_AT + 16 * grids + 4, depth);
                    grids += 1;
                }
            }
        }

        let rt = gpu::runtime(target.gpu());
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let total = stored.unwrap_or(1);
        // A value, or a knot of Turbulent Noise's lattice.
        let bytes = if self.turbulent { 8 } else { 4 };
        let values = rt.scratch(
            "bae.effects/fractal lattice",
            bytes * total.next_multiple_of(1 << 16),
        );
        if let Some(total) = stored {
            evolution.u32(16, grids as u32).u32(20, total as u32);
            let kernel = fill_kernel(&rt, self.turbulent)?;
            let offset = gpu::push_uniform(&rt, &evolution);
            let group = rt.bind_group(&kernel, &[Resource::Uniform, Resource::Buffer(&values)]);
            let size = [ROW, total.div_ceil(ROW.into()) as u32];
            gpu::dispatch(target.compute_pass(), &kernel, &group, &[offset], size);
        }
        let pixels = Pixels::new(noise, self.turbulent, kind, stored.is_some());
        let kernel = pixel_kernel(&rt, target.format(), pixels)?;
        let offset = gpu::push_uniform(&rt, &w);
        let group = rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::Buffer(&values),
                Resource::View(&out.view),
            ],
        );
        gpu::dispatch(
            target.compute_pass(),
            &kernel,
            &group,
            &[offset],
            roi.size(),
        );
        Ok(out)
    }
}

impl Fractal {
    fn write_evolution(&self, p: Params<'_>, w: &mut UniformWriter, at: usize) {
        let (evolution, seed) = if self.turbulent { (20, 23) } else { (23, 27) };
        let turns = p.f(evolution) / 360.0;
        // AE: a new lattice value every 90 degrees of evolution, so whole
        // turns of Cycle Evolution close on whole values. Turbulent Noise has
        // its octaves' depth.
        let (phase, period) = if self.turbulent {
            (0.0, 0)
        } else if p.b(25) {
            let cycle = self.number(p, 26);
            let period = (cycle * 4.0).round_ties_even().max(2.0);
            ((turns / cycle).rem_euclid(1.0) * period, period as i32)
        } else {
            (turns * 4.0, 0)
        };
        let seed = (self.number(p, seed) as u32).wrapping_mul(747_796_405);
        w.u32(at, seed)
            .f32(at + 4, phase as f32)
            .i32(at + 8, period);
    }
}

pub(crate) const LATTICE: bae_gpu::Wgsl = crate::wgsl!("lattice.wgsl");

/// Turbulent Noise's lattice.
const KNOTS: bae_gpu::Wgsl = crate::wgsl!("knots.wgsl");

fn fill_kernel(rt: &gpu::Runtime, knots: bool) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/fractal".into(),
        entry: "fill".into(),
        variant: knots.into(),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: "fractal lattice",
            wgsl: [
                LATTICE.text(),
                if knots { KNOTS.text() } else { "" },
                if knots { KNOT_CELL } else { VALUE_CELL },
                crate::wgsl!("cells.wgsl").text(),
            ]
            .concat()
            .replace("ROW", &format!("{ROW}u")),
            entry: "fill",
            bindings: vec![
                (0, Binding::Uniform(CELLS_UNIFORM as u32)),
                (1, Binding::ReadWriteBuffer),
            ],
            workgroup: [64, 1, 1],
        })
    })
}

const VALUE_CELL: &str = "alias CELL = f32;
fn cell_value(cell: vec2<i32>, plane: vec4<i32>) -> f32 { return lattice(cell, u.evolution); }
";
const KNOT_CELL: &str = "alias CELL = vec2<u32>;
fn cell_value(cell: vec2<i32>, plane: vec4<i32>) -> vec2<u32> {
    return knot(cell, plane.x, bitcast<f32>(plane.y), u.evolution.seed);
}
";

/// What a second pass is compiled for: branches a pixel would take many times
/// over.
#[derive(Clone, Copy)]
struct Pixels {
    /// The Noise Type's lookup, 0 for any, or Turbulent Noise's.
    lookup: u32,
    /// Octaves look up a second noise.
    twice: bool,
    /// The types of layered.wgsl.
    layered: bool,
    /// Of those, Subscale.
    subscale: bool,
    /// Octaves are the noise itself and add up (Basic).
    plain: bool,
    /// The first pass has the lattice values.
    stored: bool,
}

impl Pixels {
    /// For any Noise and Fractal Type, with each pixel working out its values.
    const DIRECT: Self = Self {
        lookup: 0,
        twice: true,
        layered: true,
        subscale: true,
        plain: false,
        stored: false,
    };

    fn new(noise: i64, turbulent: bool, kind: i64, stored: bool) -> Self {
        let layered = layered(kind, turbulent);
        let subscale = layered && kind == 17;
        let twice = second(kind, turbulent).is_some() && !layered;
        let plain = kind == 1 && stored;
        if turbulent {
            // One lookup does for every Noise Type.
            return Self {
                lookup: GRADIENT,
                twice: twice || !stored,
                layered,
                subscale,
                plain,
                stored,
            };
        }
        if !stored {
            return Self::DIRECT;
        }
        Self {
            // Linear is Soft Linear but for one line.
            lookup: match noise {
                1 => BLOCK,
                4 => SPLINE,
                _ => LINEAR,
            },
            twice,
            layered,
            subscale,
            plain,
            stored,
        }
    }

    fn all() -> impl Iterator<Item = Self> {
        let stored = [BLOCK, LINEAR, SPLINE, GRADIENT];
        let stored = stored.into_iter().flat_map(|lookup| {
            [(false, false), (true, false), (false, true)].map(|(twice, plain)| Self {
                lookup,
                twice,
                layered: false,
                subscale: false,
                plain,
                stored: true,
            })
        });
        let layered = [BLOCK, LINEAR, SPLINE].into_iter().flat_map(|lookup| {
            [false, true].map(|subscale| Self {
                lookup,
                twice: false,
                layered: true,
                subscale,
                plain: false,
                stored: true,
            })
        });
        let stored = stored.chain(layered);
        stored.chain([Self::DIRECT, Self::new(0, true, 1, false)])
    }
}

const BLOCK: u32 = 1;
const LINEAR: u32 = 2;
const SPLINE: u32 = 4;
const GRADIENT: u32 = 8;

fn pixel_kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    pixels: Pixels,
) -> Result<Arc<Kernel>, RenderError> {
    let Pixels {
        lookup,
        twice,
        layered,
        subscale,
        plain,
        stored,
    } = pixels;
    let key = KernelKey {
        owner: "bae.effects/fractal".into(),
        entry: "main".into(),
        variant: gpu::format_key(format)
            ^ u64::from(
                lookup << 5
                    | u32::from(subscale) << 4
                    | u32::from(layered) << 3
                    | u32::from(plain) << 2
                    | u32::from(twice) << 1
                    | u32::from(stored),
            ),
    };
    rt.kernel(&key, || {
        let gradient = lookup == GRADIENT;
        let blend = crate::wgsl!("../../../shaders/generated_blend.wgsl")
            .replace("bae_unpremultiply", "fx_unpremult");
        Ok(KernelSource {
            label: "fractal noise",
            wgsl: [
                image_grid::CHANNEL_MATH.text(),
                crate::common::STORED.text(),
                crate::wgsl!("../../../shaders/image_grid.wgsl").text(),
                &blend,
                LATTICE.text(),
                crate::wgsl!("fractal.wgsl").text(),
                if gradient { KNOTS.text() } else { "" },
                if gradient {
                    crate::wgsl!("gradient.wgsl").text()
                } else {
                    crate::wgsl!("values.wgsl").text()
                },
                if layered {
                    crate::wgsl!("layered.wgsl").text()
                } else {
                    "fn layered(pixel: vec2<f32>) -> f32 { return 0.0; }\n"
                },
                &if subscale {
                    [crate::wgsl!("subscale.wgsl").text(), &own_values()].concat()
                } else {
                    "fn subscale(pixel: vec2<f32>, f: f32) -> f32 { return 0.0; }\n".into()
                },
                &format!(
                    "const LOOKUP = {lookup}u;\nconst TWICE = {twice};\nconst LAYERED = {layered};\nconst SUBSCALE = {subscale};\nconst PLAIN = {plain};\nconst STORED = {stored};\n"
                ),
            ]
            .concat()
            .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry: "main",
            bindings: vec![
                (0, Binding::Uniform(UNIFORM as u32)),
                (1, Binding::Texture),
                (2, Binding::ReadBuffer),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

/// values.wgsl once more for pixels that work out the values they read
/// themselves: `own_noise_at`. A choice at every read made all of them slower.
fn own_values() -> String {
    let mut own = crate::wgsl!("values.wgsl").replace("if STORED {", "if false {");
    let first = own.find("fn value(").expect("the first function");
    own.drain(..first);
    for name in ["value(", "corners(", "block_at(", "spline_at(", "noise_at("] {
        own = own.replace(name, &format!("own_{name}"));
    }
    own
}

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    fill_kernel(rt, false)?;
    fill_kernel(rt, true)?;
    for pixels in Pixels::all() {
        pixel_kernel(rt, format, pixels)?;
    }
    Ok(())
}

//! Layer masks (docs/spec/ae/compositing-3d-color.md AE-CMP-036..045): which
//! masks count, how they combine, where the result can be non-zero, and the
//! geometry the GPU rasterises.
//!
//! Masks act on the layer's source in layer space, before effects and the layer
//! transform (AE-CMP-007). The render graph plans one [`MaskNode`] per masked
//! layer; the executor runs, per mask (`gpu/mask.wgsl`):
//!
//! 1. **Coverage.** The flattened path is accumulated as exact signed area per
//!    texel: every edge adds, to each texel of its rows, the part of the texel to
//!    its right (additive blending into an RG16F buffer). R holds the path's
//!    winding number, G the coverage of the Mask Expansion outline: the texels
//!    within `|expansion|` of the path ([`Outline`]), so growing is the union
//!    with it (a morphological dilation: rounded outer corners, and the whole
//!    layer once the distance reaches everywhere) and shrinking removes it
//!    from the inside (an erosion: sharp inner corners, nothing left once the
//!    distance passes the shape's inner radius). The resolve applies the fill
//!    rule, on the mask's whole area: also what lies outside the layer, so that
//!    a feather softens the mask's edges only (AE-CMP-041).
//! 2. **Feather.** A separable bell ([`feather_sigma`]),
//!    separately in x and y. Large feathers are rasterised and blurred at a
//!    reduced resolution (the result is smooth, so a bilinear upsample is
//!    indistinguishable) – the cost does not grow with the feather.
//! 3. **Combine.** `m = inverted ? 1 − cov : cov`, times the mask opacity, merged
//!    top to bottom into an accumulator with fixed-function blending: Add
//!    `acc + m − acc·m`, Subtract `acc·(1 − m)`, Intersect `acc·m`, Lighten
//!    `max`, Darken `min`, Difference `acc + m − 2·acc·m` (AE-CMP-038). The
//!    accumulator starts at 1 when the first mask intersects or darkens, else
//!    0; a first one that subtracts adds what is outside it. A single mask skips the accumulator: the layer draw
//!    applies `a + b·cov` itself.
//!
//! The layer draw then multiplies its alpha by the result (`composite.wgsl`); for
//! layers with effects, a layer-space composite applies the mask before the first
//! effect.

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use bae_model::{BezierPath, PrimPath};
use kurbo::{BezPath, PathEl, Point};

use crate::blend::MaskMode;
use crate::geom::{IRect, Rect};
use crate::input::RenderMask;

/// Mask Feather → the standard deviation of its bell, both in pixels of AE's
/// raster (AE-CMP-041). Measured in AE 26.2.1 at 1 to 120 pixels: a straight
/// edge is AE's to two levels or so. The bell is three boxes in a row
/// ([`bell`]); below 3 pixels their widths are whole pixels'.
pub fn feather_sigma(feather: f64) -> f64 {
    const FEW: [f64; 4] = [0.0, 0.764, 1.149, 1.641];
    let f = feather.max(0.0);
    if f < 3.0 {
        let i = f as usize;
        FEW[i] + (FEW[i + 1] - FEW[i]) * f.fract()
    } else {
        0.3694 * f + 0.533
    }
}

/// Three boxes of twice the standard deviation in a row, `t` such widths from
/// the middle (`bell` in `mask.wgsl`).
fn bell(t: f32) -> f32 {
    let t = t.abs();
    if t < 0.5 {
        0.75 - t * t
    } else {
        0.5 * (1.5 - t).max(0.0).powi(2)
    }
}

/// Fill rule for self-intersecting mask paths: what the path goes around twice
/// is outside (AE 26.2.1, a pentagram; AE-CMP-045).
pub const MASK_EVEN_ODD: bool = true;

/// Largest raster side in texels (the coverage buffers are scaled down beyond
/// it); leaves room for the atlas gutters within an 8192-texel page.
const MAX_TEXELS: f64 = 8000.0;

/// A path edge in raster texels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskEdge {
    /// Start.
    pub p0: [f32; 2],
    /// End.
    pub p1: [f32; 2],
    /// Winding contribution: 1, or `1 / FEATHER_STEPS` for a variable-width
    /// feather contour.
    pub weight: f32,
}

/// Nested contours between the inner and outer variable-width feather
/// boundaries (AE-CMP-043): each adds `1 / FEATHER_STEPS` of winding, so the
/// coverage ramps across the band; the blur smooths the steps.
pub const FEATHER_STEPS: usize = 16;

/// Samples per path segment for the feather contours.
const FEATHER_SAMPLES: usize = 24;

/// A feather point as (path parameter, signed radius: outward positive).
fn signed(f: &bae_model::FeatherPoint) -> (f64, f64) {
    let r = f.radius.abs();
    (
        f64::from(f.segment) + f.t,
        if f.inner || f.radius < 0.0 { -r } else { r },
    )
}

/// Widest outward and inward variable-width feather radii (pixels).
fn feather_reach(m: &RenderMask) -> (f64, f64) {
    m.shape.feather.iter().fold((0.0, 0.0), |(o, i), f| {
        let r = signed(f).1;
        (o.max(r), i.max(-r))
    })
}

/// Radius at path parameter `u` from feather points `(u, r)` (sorted), linear
/// around the closed path; one point gives a constant radius.
fn feather_radius(points: &[(f64, f64)], u: f64, period: f64) -> f64 {
    match points {
        [] => 0.0,
        [(_, r)] => *r,
        _ => {
            let next = points.iter().position(|(pu, _)| *pu > u).unwrap_or(0);
            let prev = (next + points.len() - 1) % points.len();
            let ((u0, r0), (mut u1, r1)) = (points[prev], points[next]);
            let mut u = u;
            if u1 <= u0 {
                u1 += period;
                if u < u0 {
                    u += period;
                }
            }
            let f = ((u - u0) / (u1 - u0)).clamp(0.0, 1.0);
            r0 + (r1 - r0) * f
        }
    }
}

/// Samples of a closed path (point, unit outward normal, path parameter); empty
/// for an open or degenerate path.
fn path_samples(path: &BezierPath) -> Vec<([f64; 2], [f64; 2], f64)> {
    let n = path.vertices.len();
    if !path.closed || n < 2 {
        return Vec::new();
    }
    let tangent = |list: &[[f64; 2]], i: usize| list.get(i).copied().unwrap_or([0.0, 0.0]);
    let mut samples: Vec<([f64; 2], [f64; 2], f64)> = Vec::with_capacity(n * FEATHER_SAMPLES);
    for i in 0..n {
        let j = (i + 1) % n;
        let p0 = path.vertices[i];
        let o = tangent(&path.out_tangents, i);
        let t = tangent(&path.in_tangents, j);
        let p3 = path.vertices[j];
        let p1 = [p0[0] + o[0], p0[1] + o[1]];
        let p2 = [p3[0] + t[0], p3[1] + t[1]];
        for k in 0..FEATHER_SAMPLES {
            let s = k as f64 / FEATHER_SAMPLES as f64;
            let c = 1.0 - s;
            let at = |d: usize| {
                c * c * c * p0[d]
                    + 3.0 * c * c * s * p1[d]
                    + 3.0 * c * s * s * p2[d]
                    + s * s * s * p3[d]
            };
            let der = |d: usize| {
                3.0 * c * c * (p1[d] - p0[d])
                    + 6.0 * c * s * (p2[d] - p1[d])
                    + 3.0 * s * s * (p3[d] - p2[d])
            };
            let mut dv = [der(0), der(1)];
            if dv[0].hypot(dv[1]) < 1e-9 {
                dv = [p3[0] - p0[0], p3[1] - p0[1]];
            }
            samples.push(([at(0), at(1)], dv, i as f64 + s));
        }
    }
    // Outward normals: the right-hand normal of a positively oriented path.
    let area: f64 = (0..samples.len())
        .map(|i| {
            let (a, b) = (samples[i].0, samples[(i + 1) % samples.len()].0);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let side = if area >= 0.0 { 1.0 } else { -1.0 };
    for s in &mut samples {
        let len = s.1[0].hypot(s.1[1]).max(1e-9);
        s.1 = [side * s.1[1] / len, -side * s.1[0] / len];
    }
    samples
}

/// Point and outward unit normal of a closed path at parameter `u` (segment
/// index + t), from the nearest sample.
pub fn path_frame(path: &BezierPath, u: f64) -> Option<([f64; 2], [f64; 2])> {
    let samples = path_samples(path);
    let n = path.vertices.len() as f64;
    let u = u.rem_euclid(n.max(1.0));
    samples
        .iter()
        .min_by(|a, b| (a.2 - u).abs().total_cmp(&(b.2 - u).abs()))
        .map(|s| (s.0, s.1))
}

/// Offsets of a closed path between its inner (`f` = 0) and outer (`f` = 1)
/// variable-width feather boundaries (its `feather` points), one polyline per
/// fraction, layer pixels.
pub fn feather_offsets(path: &BezierPath, fractions: &[f64]) -> Vec<Vec<Point>> {
    let samples = path_samples(path);
    if samples.is_empty() || path.feather.is_empty() {
        return Vec::new();
    }
    let n = path.vertices.len() as f64;
    let mut outer: Vec<(f64, f64)> = Vec::new();
    let mut inner: Vec<(f64, f64)> = Vec::new();
    for f in &path.feather {
        let (u, r) = signed(f);
        let u = u.rem_euclid(n);
        if r > 0.0 {
            outer.push((u, r));
        } else if r < 0.0 {
            inner.push((u, -r));
        }
    }
    outer.sort_by(|a, b| a.0.total_cmp(&b.0));
    inner.sort_by(|a, b| a.0.total_cmp(&b.0));
    fractions
        .iter()
        .map(|f| {
            samples
                .iter()
                .map(|(p, normal, u)| {
                    let (ro, ri) = (feather_radius(&outer, *u, n), feather_radius(&inner, *u, n));
                    let off = -ri + f * (ri + ro);
                    Point::new(p[0] + normal[0] * off, p[1] + normal[1] * off)
                })
                .collect()
        })
        .collect()
}

/// The feather contours of a closed mask path, in layer pixels. Coverage
/// across the band is the share of contours around a point: evenly spaced
/// contours give Feather Falloff Linear's straight ramp; Smooth (AE's default)
/// spaces them by the inverse of smoothstep, so the ramp is `3t² − 2t³` (both
/// measured in AE 26.2.1 across a 30 px feather point, 2026-12-02).
pub fn feather_contours(m: &RenderMask) -> Vec<Vec<Point>> {
    feather_contours_of(m, &m.shape)
}

/// The paths a mask's coverage averages: its motion-blur samples, or its path.
fn shapes(m: &RenderMask) -> Vec<&BezierPath> {
    if m.motion.is_empty() {
        vec![&m.shape]
    } else {
        m.motion.iter().collect()
    }
}

/// [`feather_contours`] of one of the mask's paths (a motion-blur sample).
fn feather_contours_of(m: &RenderMask, shape: &BezierPath) -> Vec<Vec<Point>> {
    let fractions: Vec<f64> = (1..=FEATHER_STEPS)
        .map(|k| {
            let y = (k as f64 - 0.5) / FEATHER_STEPS as f64;
            if m.linear_falloff {
                y
            } else {
                // t with 3t² − 2t³ = y.
                0.5 - ((1.0 - 2.0 * y).asin() / 3.0).sin()
            }
        })
        .collect();
    feather_offsets(shape, &fractions)
}

/// How a mask's expansion outline modifies its coverage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Expansion {
    /// No expansion.
    None,
    /// Union with the outline (expansion > 0).
    Grow,
    /// Minus the outline (expansion < 0).
    Shrink,
}

/// Mask Expansion's outline: the raster's texels within `distance` of the
/// path, as tiles. A tile wholly within the distance is covered; a tile on
/// its boundary lists the path segments that can be nearest to its texels,
/// and the GPU takes the distance to them per texel, anti-aliased over one
/// texel. Tiles wholly beyond the distance are left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    /// The Mask Expansion in layer pixels.
    pub distance: f32,
    /// The tiles within reach of the distance.
    pub tiles: Vec<OutlineTile>,
    /// Path segments `[x0, y0, x1, y1]` in layer pixels from the raster's
    /// origin: the boundary tiles' lists one after the other.
    pub segments: Vec<[f32; 4]>,
}

/// One tile of an [`Outline`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutlineTile {
    /// Its texels `x0, y0, x1, y1` in the raster.
    pub texels: [u32; 4],
    /// First of its segments and how many (none: wholly within the distance).
    pub segments: [u32; 2],
}

/// Largest side (texels) of an outline tile on the boundary.
const OUTLINE_TILE: u32 = 16;

/// Distance from `p` to the segment `s` (`[x0, y0, x1, y1]`).
fn point_segment(p: [f64; 2], s: &[f64; 4]) -> f64 {
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - s[0] - t * dx).hypot(p[1] - s[1] - t * dy)
}

/// Distance from `p` to the rectangle `r` (`[x0, y0, x1, y1]`).
fn point_rect(p: [f64; 2], r: &[f64; 4]) -> f64 {
    let dx = (r[0] - p[0]).max(p[0] - r[2]).max(0.0);
    let dy = (r[1] - p[1]).max(p[1] - r[3]).max(0.0);
    dx.hypot(dy)
}

fn corners(r: &[f64; 4]) -> [[f64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]]
}

/// Nearest and farthest distance from the rectangle `r` to the segment `s`
/// (the farthest at a corner: the distance to a segment is convex).
fn rect_segment(r: &[f64; 4], s: &[f64; 4]) -> (f64, f64) {
    let to_corners = corners(r).map(|c| point_segment(c, s));
    let far = to_corners.iter().copied().fold(0.0, f64::max);
    // Liang–Barsky: does the segment touch the rectangle?
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let mut touches = true;
    for (p, q) in [
        (-dx, s[0] - r[0]),
        (dx, r[2] - s[0]),
        (-dy, s[1] - r[1]),
        (dy, r[3] - s[1]),
    ] {
        if p == 0.0 {
            touches &= q >= 0.0;
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    if touches && t0 <= t1 {
        return (0.0, far);
    }
    // Apart, two convex shapes are nearest at a vertex of one of them.
    let near = to_corners
        .into_iter()
        .chain([point_rect([s[0], s[1]], r), point_rect([s[2], s[3]], r)])
        .fold(f64::INFINITY, f64::min);
    (near, far)
}

/// The [`Outline`] of the path `segments` (layer pixels from the raster's
/// origin) at `distance` on a raster of `texels` at `pixel_scale`: a quadtree
/// over the texel centres, keeping per node only the segments that can be
/// nearest to one of them within reach of the distance.
fn outline(
    segments: &[[f64; 4]],
    distance: f64,
    pixel_scale: [f64; 2],
    texels: [u32; 2],
) -> Outline {
    let mut out = Outline {
        distance: distance as f32,
        ..Outline::default()
    };
    // Coverage ramps over one texel across the distance, and counts the cells
    // it touches (see `mask.wgsl`).
    let margin = (0.5 + 1.0 / 16.0) * pixel_scale[0].max(pixel_scale[1]);
    let (lo, hi) = (distance - margin, distance + margin);
    let mut stack: Vec<([u32; 4], Vec<u32>)> = Vec::new();
    if texels[0] > 0 && texels[1] > 0 && !segments.is_empty() {
        stack.push((
            [0, 0, texels[0], texels[1]],
            (0..segments.len() as u32).collect(),
        ));
    }
    while let Some((t, candidates)) = stack.pop() {
        // The texel centres' bounds, in layer pixels.
        let centres = [
            (f64::from(t[0]) + 0.5) * pixel_scale[0],
            (f64::from(t[1]) + 0.5) * pixel_scale[1],
            (f64::from(t[2]) - 0.5) * pixel_scale[0],
            (f64::from(t[3]) - 0.5) * pixel_scale[1],
        ];
        let reach: Vec<(f64, f64)> = candidates
            .iter()
            .map(|&i| rect_segment(&centres, &segments[i as usize]))
            .collect();
        let near = reach.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
        // Every centre has a segment at most this far.
        let far = reach.iter().map(|r| r.1).fold(f64::INFINITY, f64::min);
        if near >= hi {
            continue;
        }
        if far <= lo {
            out.tiles.push(OutlineTile {
                texels: t,
                segments: [0, 0],
            });
            continue;
        }
        // A segment farther than `far` from every centre is nobody's nearest.
        let keep: Vec<u32> = candidates
            .iter()
            .zip(&reach)
            .filter(|(_, r)| r.0 <= far.min(hi))
            .map(|(i, _)| *i)
            .collect();
        let (w, h) = (t[2] - t[0], t[3] - t[1]);
        if w <= OUTLINE_TILE && h <= OUTLINE_TILE {
            out.tiles.push(OutlineTile {
                texels: t,
                segments: [out.segments.len() as u32, keep.len() as u32],
            });
            out.segments
                .extend(keep.iter().map(|&i| segments[i as usize].map(|v| v as f32)));
            continue;
        }
        let xm = if w > OUTLINE_TILE { t[0] + w / 2 } else { t[2] };
        let ym = if h > OUTLINE_TILE { t[1] + h / 2 } else { t[3] };
        for (x0, x1) in [(t[0], xm), (xm, t[2])] {
            for (y0, y1) in [(t[1], ym), (ym, t[3])] {
                if x0 < x1 && y0 < y1 {
                    stack.push(([x0, y0, x1, y1], keep.clone()));
                }
            }
        }
    }
    out
}

/// One mask, rasterised and feathered on its own buffer.
#[derive(Clone, Debug)]
pub struct MaskRaster {
    /// Mode (how it merges into the masks above).
    pub mode: MaskMode,
    /// Mask value `m = value[0] + value[1] · coverage` (inversion and opacity).
    pub value: [f32; 2],
    /// Expansion outline usage.
    pub expansion: Expansion,
    /// The expansion outline (empty without expansion).
    pub outline: Outline,
    /// Edges in raster texels.
    pub edges: Vec<MaskEdge>,
    /// Right bound of all edges (texels, at most the raster width): the edge
    /// quads reach the texel containing it, beyond which windings cancel.
    pub xmax: f32,
    /// Raster region in layer pixels.
    pub rect: IRect,
    /// Layer pixels per raster texel along x and y (reduced separately for
    /// large feathers).
    pub pixel_scale: [f64; 2],
    /// Gaussian sigma in raster texels (x, y); 0 = no feather on that axis.
    pub sigma: [f32; 2],
    /// The layer frame in raster texels: coverage outside it is 0 (decal border).
    pub clip: Option<[f32; 4]>,
    /// The texels drawn (x0, y0, x1, y1 of the raster's texels): all of them
    /// for a layer shown whole; for a layer the view cuts off, the part it
    /// shows plus the blur's reach, snapped out to [`WINDOW_GRID`] texels.
    pub window: [u32; 4],
}

impl MaskRaster {
    /// Size in texels of what is drawn (the window).
    pub fn texels(&self) -> [u32; 2] {
        let [x0, y0, x1, y1] = self.window;
        [x1 - x0, y1 - y0]
    }

    /// The whole raster's size in texels.
    pub fn full_texels(&self) -> [u32; 2] {
        texels_xy(self.rect, self.pixel_scale)
    }

    /// The window covering `visible` (layer pixels): its texels plus what the
    /// feather and the bilinear reads reach, snapped out to [`WINDOW_GRID`]
    /// texels (it changes only when the visible part crosses a grid line).
    fn window_for(&self, visible: IRect) -> [u32; 4] {
        let reach = self.sigma.map(|s| kernel_radius(s) as i64 + 2);
        let full = self.full_texels();
        let origin = [f64::from(self.rect.x0), f64::from(self.rect.y0)];
        let lo = [visible.x0, visible.y0];
        let hi = [visible.x1, visible.y1];
        let mut w = [0u32; 4];
        for i in 0..2 {
            let a =
                ((f64::from(lo[i]) - origin[i]) / self.pixel_scale[i]).floor() as i64 - reach[i];
            let b = ((f64::from(hi[i]) - origin[i]) / self.pixel_scale[i]).ceil() as i64 + reach[i];
            w[i] = snap_down(a).clamp(0, i64::from(full[i])) as u32;
            w[i + 2] = snap_up(b).clamp(i64::from(w[i]), i64::from(full[i])) as u32;
        }
        w
    }
}

/// Grid (texels of a raster, from its origin) the window of a layer cut off
/// by the view snaps out to.
pub const WINDOW_GRID: i64 = 128;

fn snap_down(v: i64) -> i64 {
    v.div_euclid(WINDOW_GRID) * WINDOW_GRID
}

fn snap_up(v: i64) -> i64 {
    (v + WINDOW_GRID - 1).div_euclid(WINDOW_GRID) * WINDOW_GRID
}

/// The mask stage of a layer.
#[derive(Clone, Debug)]
pub struct MaskNode {
    /// The layer.
    pub layer: PrimPath,
    /// Active masks, top first.
    pub rasters: Vec<MaskRaster>,
    /// Initial accumulator value (1 when the first mask subtracts, intersects or
    /// darkens).
    pub init: f32,
    /// Accumulator region in layer pixels (with one mask, the raster itself is
    /// the output and this is unused).
    pub rect: IRect,
    /// Layer pixels per accumulator texel.
    pub pixel_scale: f64,
    /// The accumulator texels drawn ([`MaskRaster::window`]).
    pub window: [u32; 4],
}

impl MaskNode {
    /// The output is the single raster's coverage (the draw applies its value)
    /// rather than a combined accumulator.
    pub fn is_single(&self) -> bool {
        self.rasters.len() == 1
    }
}

/// The masks of a layer that affect its alpha (closed, mode not None), and how
/// they start.
pub(crate) struct MaskStack<'a> {
    masks: Vec<Cow<'a, RenderMask>>,
    init: f32,
}

impl<'a> MaskStack<'a> {
    /// `None` when no mask affects alpha (AE-CMP-036: open paths and None masks
    /// never do).
    pub fn new(masks: &'a [RenderMask]) -> Option<Self> {
        let mut masks: Vec<Cow<'_, RenderMask>> = masks
            .iter()
            .filter(|m| m.mode != MaskMode::None && m.shape.closed)
            .map(Cow::Borrowed)
            .collect();
        let first = masks.first_mut()?;
        // The first of all taken away from the layer is what is left added: its
        // opacity is that of the rest, and inside nothing stays (AE 26.2.1).
        if first.mode == MaskMode::Subtract {
            let first = first.to_mut();
            first.mode = MaskMode::Add;
            first.inverted = !first.inverted;
        }
        let init = match first.mode {
            MaskMode::Intersect | MaskMode::Darken => 1.0,
            _ => 0.0,
        };
        Some(Self { masks, init })
    }

    /// What the layer draw applies to the node's output: `M = a + b · v`.
    pub fn output_value(&self) -> [f32; 2] {
        match self.masks.as_slice() {
            // With one mask the accumulator is `init` merged with `m`: `m`.
            [only] => mask_value(only),
            _ => [0.0, 1.0],
        }
    }

    /// Layer-space bounds (`unit` layer pixels at most to a pixel of AE's
    /// raster) outside which the combined mask is 0, `None` when it
    /// can be non-zero anywhere (inverted masks, a first one that subtracts).
    pub fn support(&self, unit: f64) -> Option<Rect> {
        let mut acc: Option<Rect> = if self.init > 0.0 {
            None
        } else {
            Some(Rect::default())
        };
        for m in &self.masks {
            let own = mask_support(m, unit);
            acc = match m.mode {
                MaskMode::Add | MaskMode::Lighten | MaskMode::Difference => match (acc, own) {
                    (Some(a), Some(b)) => Some(union(&a, &b)),
                    _ => None,
                },
                MaskMode::Intersect | MaskMode::Darken => match (acc, own) {
                    (Some(a), Some(b)) => Some(intersect(&a, &b)),
                    (None, b) => b,
                    (a, None) => a,
                },
                MaskMode::Subtract | MaskMode::None => acc,
            };
        }
        acc
    }

    /// Hash of everything that affects the result.
    pub fn hash_into(&self, h: &mut impl Hasher) {
        self.masks.len().hash(h);
        for m in &self.masks {
            m.hash_into(h);
        }
    }

    /// Plans the GPU work for an output covering `visible` (layer pixels) at
    /// `pixel_scale` layer pixels per texel (`unit` to a pixel AE draws the
    /// masks by, [`touched`]), of a layer whose output would
    /// cover `full` were it shown whole. `frame` is the layer frame for
    /// raster layers (coverage outside it is 0 before feathering).
    ///
    /// The rasters are planned for `full` and only their window over
    /// `visible` is drawn: a layer the view cuts off gets the very texels it
    /// would have shown whole, whatever the cut. Rasters too large to plan
    /// whole are planned for `visible` instead (feathered ones snapped out to
    /// [`WINDOW_GRID`] layer pixels, so they change less often).
    pub fn plan(
        &self,
        layer: &PrimPath,
        full: IRect,
        visible: IRect,
        pixel_scale: f64,
        unit: f64,
        frame: Option<Rect>,
    ) -> MaskNode {
        let side = |r: IRect| f64::from(r.width().max(r.height()).max(1));
        if side(full) / pixel_scale <= MAX_TEXELS {
            let rasters: Option<Vec<MaskRaster>> = self
                .masks
                .iter()
                .map(|m| {
                    let (mut r, resized) = plan_raster(m, full, pixel_scale, unit, frame);
                    r.window = r.window_for(visible);
                    (!resized).then_some(r)
                })
                .collect();
            if let Some(rasters) = rasters {
                let acc = crate::source::texels_for(full, pixel_scale);
                let mut window = [0u32; 4];
                for i in 0..2 {
                    let (lo, hi) = if i == 0 {
                        (visible.x0 - full.x0, visible.x1 - full.x0)
                    } else {
                        (visible.y0 - full.y0, visible.y1 - full.y0)
                    };
                    let a = (f64::from(lo) / pixel_scale).floor() as i64 - 1;
                    let b = (f64::from(hi) / pixel_scale).ceil() as i64 + 1;
                    window[i] = snap_down(a).clamp(0, i64::from(acc[i])) as u32;
                    window[i + 2] =
                        snap_up(b).clamp(i64::from(window[i]), i64::from(acc[i])) as u32;
                }
                return MaskNode {
                    layer: layer.clone(),
                    rasters,
                    init: self.init,
                    rect: full,
                    pixel_scale,
                    window,
                };
            }
        }
        let pixel_scale = pixel_scale.max(side(visible) / MAX_TEXELS);
        let snapped = IRect::new(
            snap_down(i64::from(visible.x0)) as i32,
            snap_down(i64::from(visible.y0)) as i32,
            snap_up(i64::from(visible.x1)) as i32,
            snap_up(i64::from(visible.y1)) as i32,
        )
        .intersect(&full);
        let rasters = self
            .masks
            .iter()
            .map(|m| {
                let feathered = sigma_px(m, unit).iter().any(|s| *s > 0.0);
                let region = if feathered { snapped } else { visible };
                let (mut r, _) = plan_raster(m, region, pixel_scale, unit, frame);
                let [w, h] = r.full_texels();
                r.window = [0, 0, w, h];
                r
            })
            .collect();
        let [w, h] = crate::source::texels_for(visible, pixel_scale);
        MaskNode {
            layer: layer.clone(),
            rasters,
            init: self.init,
            rect: visible,
            pixel_scale,
            window: [0, 0, w, h],
        }
    }
}

/// `m = a + b · coverage` of one mask (AE-CMP-039/040).
fn mask_value(m: &RenderMask) -> [f32; 2] {
    let opacity = m.opacity.clamp(0.0, 1.0);
    if m.inverted {
        [opacity, -opacity]
    } else {
        [0.0, opacity]
    }
}

/// Feather sigmas in layer pixels, `unit` of them to a pixel of AE's raster.
fn sigma_px(m: &RenderMask, unit: f64) -> [f64; 2] {
    // Variable-width feather: at least enough blur to smooth its contour steps.
    let (out, inn) = feather_reach(m);
    let steps = 0.5 * (out + inn) / FEATHER_STEPS as f64;
    // (Out of an expression or a damaged project it may be anything: what is
    // added to it still has to be a pixel's coordinate.)
    const FAR: f64 = 1e7;
    m.feather.map(|f| {
        (feather_sigma(f64::from(f) / unit) * unit)
            .max(steps)
            .min(FAR)
    })
}

/// Bounds where one mask's value can be non-zero (`None`: anywhere).
fn mask_support(m: &RenderMask, unit: f64) -> Option<Rect> {
    if m.opacity <= 0.0 {
        return Some(Rect::default());
    }
    if m.inverted {
        return None;
    }
    Some(geometry_support(m, unit).unwrap_or_default())
}

/// Bounds of a mask's (expanded, feathered) coverage, ignoring inversion and
/// opacity; `None` for an empty path.
fn geometry_support(m: &RenderMask, unit: f64) -> Option<Rect> {
    let b = shapes(m)
        .into_iter()
        .filter_map(path_bounds)
        .reduce(|a, b| union(&a, &b))?;
    let s = sigma_px(m, unit);
    let grow = f64::from(m.expansion).max(0.0) + feather_reach(m).0 + unit.max(1.0);
    Some(Rect::new(
        b.x0 - grow - 3.0 * s[0],
        b.y0 - grow - 3.0 * s[1],
        b.x1 + grow + 3.0 * s[0],
        b.y1 + grow + 3.0 * s[1],
    ))
}

/// Bounds of a path's vertices and control points (contains the curve).
fn path_bounds(path: &BezierPath) -> Option<Rect> {
    let mut r = Rect::new(
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut add = |p: [f64; 2]| {
        if p[0].is_finite() && p[1].is_finite() {
            r.x0 = r.x0.min(p[0]);
            r.y0 = r.y0.min(p[1]);
            r.x1 = r.x1.max(p[0]);
            r.y1 = r.y1.max(p[1]);
        }
    };
    for (i, v) in path.vertices.iter().enumerate() {
        add(*v);
        for list in [&path.in_tangents, &path.out_tangents] {
            if let Some(t) = list.get(i) {
                add([v[0] + t[0], v[1] + t[1]]);
            }
        }
    }
    (r.x0 <= r.x1 && r.y0 <= r.y1).then_some(r)
}

fn union(a: &Rect, b: &Rect) -> Rect {
    if a.is_empty() {
        return *b;
    }
    if b.is_empty() {
        return *a;
    }
    Rect::new(
        a.x0.min(b.x0),
        a.y0.min(b.y0),
        a.x1.max(b.x1),
        a.y1.max(b.y1),
    )
}

/// Intersection (empty rectangles stay empty).
pub(crate) fn intersect(a: &Rect, b: &Rect) -> Rect {
    let r = Rect::new(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    );
    if r.is_empty() { Rect::default() } else { r }
}

/// [`kurbo::flatten`] of a path anywhere: points nothing can be drawn at come
/// to the edge of what can ([`bae_model::drawable`]).
pub fn flatten(
    path: impl IntoIterator<Item = PathEl>,
    tolerance: f64,
    callback: impl FnMut(PathEl),
) {
    let near = |p: Point| Point::new(bae_model::drawable(p.x), bae_model::drawable(p.y));
    let path = path.into_iter().map(|el| match el {
        PathEl::MoveTo(p) => PathEl::MoveTo(near(p)),
        PathEl::LineTo(p) => PathEl::LineTo(near(p)),
        PathEl::QuadTo(a, p) => PathEl::QuadTo(near(a), near(p)),
        PathEl::CurveTo(a, b, p) => PathEl::CurveTo(near(a), near(b), near(p)),
        PathEl::ClosePath => PathEl::ClosePath,
    });
    kurbo::flatten(path, tolerance, callback);
}

/// The sub-paths of `path` as AE 26.2.1 draws them, `unit` layer pixels to a
/// pixel of its raster: a curve is halved until its control points lie within
/// 0.07 pixels of the thirds of its chord (measured; the longer way plus half
/// the shorter). Closed, no point twice.
fn polygons(path: &BezPath, unit: f64) -> Vec<Vec<Point>> {
    /// Curves so long are out of all bounds ([`bae_model::drawable`]).
    const HALVINGS: u32 = 12;
    let flat = 0.07 * unit;
    let mut out: Vec<Vec<Point>> = Vec::new();
    let mut last = Point::ZERO;
    let add = |out: &mut Vec<Vec<Point>>, p: Point| {
        if let Some(points) = out.last_mut()
            && points.last() != Some(&p)
        {
            points.push(p);
        }
    };
    for el in path.iter() {
        match el {
            PathEl::MoveTo(p) => {
                out.push(vec![p]);
                last = p;
            }
            PathEl::LineTo(p) => {
                add(&mut out, p);
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                let mut left = vec![([last, a, b, p], 0)];
                while let Some((c, depth)) = left.pop() {
                    let off = |q: Point, near: Point, far: Point| {
                        let x = (q.x - (2.0 * near.x + far.x) / 3.0).abs();
                        let y = (q.y - (2.0 * near.y + far.y) / 3.0).abs();
                        x.max(y) + 0.5 * x.min(y)
                    };
                    let far = off(c[1], c[0], c[3]).max(off(c[2], c[3], c[0]));
                    if depth >= HALVINGS || (depth > 0 && far <= flat) {
                        add(&mut out, c[3]);
                        continue;
                    }
                    let [ab, bc, cd] = [0, 1, 2].map(|i| c[i].midpoint(c[i + 1]));
                    let (abc, bcd) = (ab.midpoint(bc), bc.midpoint(cd));
                    let half = abc.midpoint(bcd);
                    left.push(([half, bcd, cd, c[3]], depth + 1));
                    left.push(([c[0], ab, abc, half], depth + 1));
                }
                last = p;
            }
            // (Masks have no quadratic curves.)
            PathEl::QuadTo(_, p) => {
                add(&mut out, p);
                last = p;
            }
            PathEl::ClosePath => {}
        }
    }
    for points in &mut out {
        while points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
    }
    out.retain(|points| points.len() > 1);
    out
}

/// AE's coverage counts 16 × 16 cells of a pixel, each one the shape touches
/// (26.2.1, measured: the rule is its own values to a level or so, whatever
/// the angle). That is the shape grown by half a cell all around; an edge
/// along the pixels reaches the next line between cells, and stays where it
/// is on one. The edges of `points` so moved, joined; `unit`: layer pixels to
/// a pixel.
fn touched(points: &[Point], unit: f64, mut edge: impl FnMut(Point, Point)) {
    let n = points.len();
    let next = |i: usize| points[(i + 1) % n];
    let area: f64 = (0..n)
        .map(|i| points[i].x * next(i).y - next(i).x * points[i].y)
        .sum();
    let side = if area < 0.0 { -1.0 } else { 1.0 };
    let cell = unit / 16.0;
    // `v` moved out (`way`: -1, 1) to a line between cells. On one, the cells
    // to the right and below are touched too, but for a whole pixel's.
    let snap = |v: f64, way: f64| {
        let line = (v / cell).round();
        if (v / cell - line).abs() > 1e-6 {
            (way * v / cell).ceil() * way * cell
        } else if way > 0.0 && line.rem_euclid(16.0) != 0.0 {
            (line + 1.0) * cell
        } else {
            line * cell
        }
    };
    let moved = |i: usize| {
        let (a, b) = (points[i], next(i));
        // The outward normal.
        let (nx, ny) = (side * (b.y - a.y), side * (a.x - b.x));
        if nx.abs() <= 1e-9 * ny.abs() {
            let y = snap(a.y, ny.signum());
            (Point::new(a.x, y), Point::new(b.x, y), Some(true))
        } else if ny.abs() <= 1e-9 * nx.abs() {
            let x = snap(a.x, nx.signum());
            (Point::new(x, a.y), Point::new(x, b.y), Some(false))
        } else {
            let out = kurbo::Vec2::new(nx.signum(), ny.signum()) * (0.5 * cell);
            (a + out, b + out, None)
        }
    };
    let edges: Vec<_> = (0..n).map(moved).collect();
    for i in 0..n {
        let (a, mut b, along) = edges[i];
        let (mut c, _, then) = edges[(i + 1) % n];
        let mut a = a;
        // Where an edge across and one down meet, they meet in a corner.
        let corner = |flat: &Point, up: &Point| Point::new(up.x, flat.y);
        match (along, then) {
            (Some(true), Some(false)) => (b, c) = (corner(&b, &c), corner(&b, &c)),
            (Some(false), Some(true)) => (b, c) = (corner(&c, &b), corner(&c, &b)),
            _ => {}
        }
        match (edges[(i + n - 1) % n].2, along) {
            (Some(true), Some(false)) => a = corner(&edges[(i + n - 1) % n].1, &a),
            (Some(false), Some(true)) => a = corner(&a, &edges[(i + n - 1) % n].1),
            _ => {}
        }
        edge(a, b);
        if b != c {
            edge(b, c);
        }
    }
}

/// AE's vertex + relative-tangent form as a kurbo path (one closed sub-path).
pub fn to_bez_path(path: &BezierPath) -> BezPath {
    let mut out = BezPath::new();
    let n = path.vertices.len();
    if n == 0 {
        return out;
    }
    let point = |p: [f64; 2]| Point::new(bae_model::drawable(p[0]), bae_model::drawable(p[1]));
    let tangent = |list: &[[f64; 2]], k: usize| list.get(k).copied().unwrap_or([0.0, 0.0]);
    out.move_to(point(path.vertices[0]));
    let segments = if path.closed { n } else { n - 1 };
    for i in 0..segments {
        let j = (i + 1) % n;
        let (v0, v1) = (path.vertices[i], path.vertices[j]);
        let o = tangent(&path.out_tangents, i);
        let t = tangent(&path.in_tangents, j);
        if o == [0.0, 0.0] && t == [0.0, 0.0] {
            out.line_to(point(v1));
        } else {
            out.curve_to(
                point([v0[0] + o[0], v0[1] + o[1]]),
                point([v1[0] + t[0], v1[1] + t[1]]),
                point(v1),
            );
        }
    }
    if path.closed {
        out.close_path();
    }
    out
}

/// Plans one mask's raster for an output `region` (layer px) at `pixel_scale`.
/// The raster of `m` covering `region`, and whether it had to be reduced to
/// fit [`MAX_TEXELS`].
fn plan_raster(
    m: &RenderMask,
    region: IRect,
    pixel_scale: f64,
    unit: f64,
    frame: Option<Rect>,
) -> (MaskRaster, bool) {
    let sigma = sigma_px(m, unit);
    // Reduce each axis so its sigma keeps 3–6 texels: the blur costs at most
    // 37 taps per pass whatever the feather, on a buffer a fraction of the size.
    let mut reduce = sigma.map(|s| (s / pixel_scale / 3.0).floor().max(1.0));
    // Coverage needed: the output region plus the blur's reach, clipped to the
    // layer frame (decal) and to where this mask can be non-zero.
    let support = geometry_support(m, unit);
    let rect_for = |reduce: [f64; 2]| {
        let mx = (3.0 * sigma[0] + 2.0 * pixel_scale * reduce[0]).ceil() as i32;
        let my = (3.0 * sigma[1] + 2.0 * pixel_scale * reduce[1]).ceil() as i32;
        let mut rect = IRect::new(
            region.x0 - mx,
            region.y0 - my,
            region.x1 + mx,
            region.y1 + my,
        );
        if let Some(f) = frame {
            rect = rect.intersect(&f.round_out().inflate(1));
        }
        if let Some(s) = support {
            rect = rect.intersect(&s.round_out());
        }
        on_texels(rect, pixel_scale)
    };
    let mut rect = rect_for(reduce);
    let side = [
        f64::from(rect.width().max(1)),
        f64::from(rect.height().max(1)),
    ];
    let resized = (0..2).any(|i| side[i] / (pixel_scale * reduce[i]) > MAX_TEXELS);
    if resized {
        for i in 0..2 {
            reduce[i] = reduce[i].max((side[i] / (MAX_TEXELS * pixel_scale)).ceil());
        }
        rect = rect_for(reduce);
    }
    let empty = rect.is_empty();
    if empty {
        // Nothing to rasterise: a 1-texel buffer of zero coverage.
        rect = IRect::new(region.x0, region.y0, region.x0 + 1, region.y0 + 1);
    }
    let ps = [pixel_scale * reduce[0], pixel_scale * reduce[1]];
    let [tw, th] = texels_xy(rect, ps);
    let (ox, oy) = (f64::from(rect.x0), f64::from(rect.y0));
    let to_texel = |p: Point| [((p.x - ox) / ps[0]) as f32, ((p.y - oy) / ps[1]) as f32];

    let mut edges = Vec::new();
    let mut expansion_outline = Outline::default();
    let mut xmax = f32::NEG_INFINITY;
    // Motion blur: every sample's path at 1/N of the winding, so the coverage
    // is their average.
    let samples = shapes(m);
    let share = 1.0 / samples.len().max(1) as f32;
    for (k, shape) in samples.into_iter().enumerate() {
        let contours = if empty {
            Vec::new()
        } else {
            feather_contours_of(m, shape)
        };
        if !empty {
            let path = to_bez_path(shape);
            // As finely as AE's raster has them, or a feather's coarser one.
            let fine = unit.max(ps[0].min(ps[1])).max(2e-3);
            let mut push = |el_path: &BezPath| {
                let mut edge = |a: Point, b: Point| {
                    let (p0, p1) = (to_texel(a), to_texel(b));
                    if p0[1] == p1[1] {
                        return;
                    }
                    // Every edge counts for the right bound (edges right of the raster
                    // still close the winding of the texels left of them).
                    xmax = xmax.max(p0[0].max(p1[0]));
                    let (ylo, yhi) = (p0[1].min(p1[1]), p0[1].max(p1[1]));
                    if yhi <= 0.0 || ylo >= th as f32 || p0[0].min(p1[0]) >= tw as f32 {
                        return;
                    }
                    edges.push(MaskEdge {
                        p0,
                        p1,
                        weight: if contours.is_empty() {
                            share
                        } else {
                            share / FEATHER_STEPS as f32
                        },
                    });
                };
                // (Fill closes every sub-path.)
                for points in polygons(el_path, fine) {
                    touched(&points, unit, &mut edge);
                }
            };
            if contours.is_empty() {
                push(&path);
            } else {
                for c in &contours {
                    let mut bez = BezPath::new();
                    bez.move_to(c[0]);
                    for p in &c[1..] {
                        bez.line_to(*p);
                    }
                    bez.close_path();
                    push(&bez);
                }
            }
            // The expansion outline: of the frame's path only.
            if m.expansion.abs() > 1e-6 && k == 0 {
                let mut segments: Vec<[f64; 4]> = Vec::new();
                let (mut start, mut last) = (Point::ZERO, Point::ZERO);
                let mut segment = |a: Point, b: Point| {
                    if a != b {
                        segments.push([a.x - ox, a.y - oy, b.x - ox, b.y - oy]);
                    }
                };
                // In few lines: every texel near it looks for the nearest, and
                // AE's own outline is no closer to the curve (AE-CMP-044).
                let tolerance = (0.05 * ps[0].min(ps[1])).max(1e-4);
                flatten(path.iter(), tolerance, |el| match el {
                    PathEl::MoveTo(p) => {
                        segment(last, start);
                        (start, last) = (p, p);
                    }
                    PathEl::LineTo(p) => {
                        segment(last, p);
                        last = p;
                    }
                    PathEl::ClosePath => {
                        segment(last, start);
                        last = start;
                    }
                    PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
                });
                // The fill closes open sub-paths: so does the outline.
                segment(last, start);
                expansion_outline = outline(&segments, f64::from(m.expansion.abs()), ps, [tw, th]);
                if m.expansion < 0.0 {
                    // Taken away: its cells are the ones the rest leaves.
                    expansion_outline.distance *= -1.0;
                }
            }
        }
    }
    let expansion = if empty || m.expansion.abs() <= 1e-6 {
        Expansion::None
    } else if m.expansion > 0.0 {
        Expansion::Grow
    } else {
        Expansion::Shrink
    };
    let clip = frame.map(|f| {
        [
            ((f.x0 - ox) / ps[0]) as f32,
            ((f.y0 - oy) / ps[1]) as f32,
            ((f.x1 - ox) / ps[0]) as f32,
            ((f.y1 - oy) / ps[1]) as f32,
        ]
    });
    (
        MaskRaster {
            mode: m.mode,
            value: mask_value(m),
            expansion,
            outline: expansion_outline,
            edges,
            xmax: xmax.clamp(-1.0, tw as f32),
            rect,
            pixel_scale: ps,
            sigma: [(sigma[0] / ps[0]) as f32, (sigma[1] / ps[1]) as f32],
            clip,
            window: [0, 0, tw, th],
        },
        resized,
    )
}

/// `rect` out to whole texels of `pixel_scale` pixels, counted from the
/// layer's corner: rasters then share their texels with the layer's picture
/// at a reduced resolution.
pub fn on_texels(rect: IRect, pixel_scale: f64) -> IRect {
    let texel = pixel_scale.round();
    if !(2.0..=4096.0).contains(&texel) || (pixel_scale - texel).abs() > 1e-6 || rect.is_empty() {
        return rect;
    }
    let texel = texel as i32;
    let down = |v: i32| v.div_euclid(texel) * texel;
    IRect::new(
        down(rect.x0),
        down(rect.y0),
        -down(-rect.x1),
        -down(-rect.y1),
    )
}

/// Texels covering `rect` (pixels) at `pixel_scale` pixels per texel per axis.
pub fn texels_xy(rect: IRect, pixel_scale: [f64; 2]) -> [u32; 2] {
    let n = |v: u32, s: f64| ((f64::from(v) / s.max(1e-9)) - 1e-9).ceil().max(0.0) as u32;
    [
        n(rect.width(), pixel_scale[0]),
        n(rect.height(), pixel_scale[1]),
    ]
}

/// Normalised Gaussian kernel radius (taps each side) for `sigma` texels.
pub fn kernel_radius(sigma: f32) -> u32 {
    if sigma < 0.05 {
        0
    } else {
        (3.0 * sigma).ceil() as u32
    }
}

/// `1 / Σ w(i)` for the shader's weights `w(i) = bell(i / 2σ)`, `|i| ≤ radius`.
pub fn kernel_norm(sigma: f32) -> f32 {
    let r = kernel_radius(sigma) as i32;
    if r == 0 {
        return 1.0;
    }
    let sum: f32 = (-r..=r).map(|i| bell(i as f32 / (2.0 * sigma))).sum();
    1.0 / sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_path(x0: f64, y0: f64, x1: f64, y1: f64) -> BezierPath {
        BezierPath {
            vertices: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            in_tangents: vec![[0.0, 0.0]; 4],
            out_tangents: vec![[0.0, 0.0]; 4],
            closed: true,
            feather: Vec::new(),
        }
    }

    fn mask(mode: MaskMode, shape: BezierPath) -> RenderMask {
        RenderMask {
            path: PrimPath::new("/comps/c/layers/l/masks/m").unwrap(),
            shape,
            mode,
            inverted: false,
            opacity: 1.0,
            feather: [0.0, 0.0],
            expansion: 0.0,
            linear_falloff: false,
            motion: Vec::new(),
        }
    }

    /// Vertices of a damaged project, or out of an expression: a few lines,
    /// not more of them than there is memory for.
    #[test]
    fn a_path_to_nowhere_is_cut_into_few_lines() {
        let far = [1e200, f64::INFINITY];
        let path = BezierPath {
            vertices: vec![[0.0, 0.0], far, [f64::NAN, 5.0]],
            in_tangents: vec![[-1e300, 3.0]; 3],
            out_tangents: vec![[4.0, 1e300]; 3],
            closed: true,
            feather: Vec::new(),
        };
        let mut lines = 0;
        flatten(to_bez_path(&path).iter(), 0.05, |el| {
            if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
                assert!(p.x.is_finite() && p.y.is_finite());
            }
            lines += 1;
        });
        assert!((4..200_000).contains(&lines), "{lines}");
    }

    #[test]
    fn feather_points_make_nested_contours_out_to_their_radius() {
        let mut m = mask(MaskMode::Add, rect_path(0.0, 0.0, 100.0, 100.0));
        m.shape.feather = vec![bae_model::FeatherPoint {
            segment: 0,
            t: 0.5,
            radius: 20.0,
            ..Default::default()
        }];
        // Smooth (the default) spaces the contours closer in the middle of the
        // band (smoothstep's steep part), sparser at both ends.
        let smooth = feather_contours(&m);
        m.linear_falloff = true;
        let contours = feather_contours(&m);
        assert_eq!(contours.len(), FEATHER_STEPS);
        // One outward point: a constant radius; the outermost contour sits just
        // inside it, the innermost just outside the path.
        let reach = |c: &[Point]| {
            c.iter()
                .map(|p| (-p.y).max(p.x - 100.0))
                .fold(f64::MIN, f64::max)
        };
        let step = 20.0 / FEATHER_STEPS as f64;
        assert!((reach(&contours[FEATHER_STEPS - 1]) - (20.0 - step / 2.0)).abs() < 0.5);
        assert!((reach(&contours[0]) - step / 2.0).abs() < 0.5);
        assert!(reach(&smooth[0]) > reach(&contours[0]));
        assert!(reach(&smooth[FEATHER_STEPS - 1]) < reach(&contours[FEATHER_STEPS - 1]));
        // The raster draws them at 1/N winding each.
        let (r, _) = plan_raster(&m, IRect::new(-40, -40, 140, 140), 1.0, 1.0, None);
        assert!(
            r.edges
                .iter()
                .all(|e| (e.weight - 1.0 / FEATHER_STEPS as f32).abs() < 1e-6)
        );
        assert!(r.sigma[0] > 0.0);
    }

    #[test]
    fn only_closed_masks_with_a_mode_count() {
        let mut open = rect_path(0.0, 0.0, 10.0, 10.0);
        open.closed = false;
        let masks = [
            mask(MaskMode::None, rect_path(0.0, 0.0, 10.0, 10.0)),
            mask(MaskMode::Add, open),
        ];
        assert!(MaskStack::new(&masks).is_none());
    }

    #[test]
    fn start_value_and_single_mask_value() {
        let r = rect_path(0.0, 0.0, 10.0, 10.0);
        for (mode, init, value) in [
            (MaskMode::Add, 0.0, [0.0, 1.0]),
            // As an inverted mask that adds.
            (MaskMode::Subtract, 0.0, [1.0, -1.0]),
            (MaskMode::Intersect, 1.0, [0.0, 1.0]),
            (MaskMode::Lighten, 0.0, [0.0, 1.0]),
            (MaskMode::Darken, 1.0, [0.0, 1.0]),
            (MaskMode::Difference, 0.0, [0.0, 1.0]),
        ] {
            let masks = [mask(mode, r.clone())];
            let s = MaskStack::new(&masks).unwrap();
            assert_eq!(s.init, init, "{mode:?}");
            assert_eq!(s.output_value(), value, "{mode:?}");
        }
        let mut inv = mask(MaskMode::Add, r);
        inv.inverted = true;
        inv.opacity = 0.5;
        let masks = [inv];
        assert_eq!(MaskStack::new(&masks).unwrap().output_value(), [0.5, -0.5]);
        let mut first = masks[0].clone();
        first.mode = MaskMode::Subtract;
        let masks = [first];
        assert_eq!(MaskStack::new(&masks).unwrap().output_value(), [0.0, 0.5]);
    }

    #[test]
    fn support_bounds_follow_the_modes() {
        let a = mask(MaskMode::Add, rect_path(0.0, 0.0, 10.0, 10.0));
        let b = mask(MaskMode::Add, rect_path(20.0, 0.0, 30.0, 10.0));
        let masks = [a.clone(), b.clone()];
        let s = MaskStack::new(&masks).unwrap().support(1.0).unwrap();
        assert_eq!((s.x0, s.x1), (-1.0, 31.0));

        let mut i = b.clone();
        i.mode = MaskMode::Intersect;
        let masks = [a.clone(), i];
        assert!(
            MaskStack::new(&masks)
                .unwrap()
                .support(1.0)
                .unwrap()
                .is_empty()
        );

        let mut sub = a.clone();
        sub.mode = MaskMode::Subtract;
        let masks = [sub];
        assert!(MaskStack::new(&masks).unwrap().support(1.0).is_none());

        let mut inv = a.clone();
        inv.inverted = true;
        let masks = [inv];
        assert!(MaskStack::new(&masks).unwrap().support(1.0).is_none());

        let mut f = a;
        f.feather = [10.0, 0.0];
        f.expansion = 5.0;
        let masks = [f];
        let s = MaskStack::new(&masks).unwrap().support(1.0).unwrap();
        let grow = 5.0 + 1.0 + 3.0 * feather_sigma(10.0);
        assert!((s.x0 + grow).abs() < 1e-6 && (s.y0 + 6.0).abs() < 1e-6);
    }

    /// More feather than there are pixels: the mask still covers the layer.
    #[test]
    fn a_feather_of_any_size_has_a_raster() {
        let region = IRect::new(-50, -50, 1970, 1130);
        for feather in [1e6, 1e12, f32::MAX, f32::INFINITY, f32::NAN] {
            let mut m = mask(MaskMode::Add, rect_path(0.0, 0.0, 1920.0, 1080.0));
            m.feather = [feather, 20.0];
            let (raster, _) = plan_raster(&m, region, 1.0, 1.0, None);
            let (r, scale) = (raster.rect, raster.pixel_scale);
            let texels = [
                f64::from(r.width()) / scale[0],
                f64::from(r.height()) / scale[1],
            ];
            assert!(r.x0 <= 0 && r.x1 >= 1920, "{feather}: {r:?}");
            let fits = |t: f64| (1.0..=MAX_TEXELS + 1.0).contains(&t);
            assert!(texels.into_iter().all(fits), "{feather}: {texels:?}");
        }
    }

    #[test]
    fn raster_edges_are_in_texels_and_reduced_for_large_feathers() {
        let masks = [mask(MaskMode::Add, rect_path(10.0, 10.0, 90.0, 90.0))];
        let stack = MaskStack::new(&masks).unwrap();
        let node = stack.plan(
            &PrimPath::new("/c/l").unwrap(),
            IRect::new(0, 0, 100, 100),
            IRect::new(0, 0, 100, 100),
            1.0,
            1.0,
            Some(Rect::from_size(100.0, 100.0)),
        );
        let r = &node.rasters[0];
        assert_eq!(r.pixel_scale, [1.0, 1.0]);
        assert_eq!(r.rect.x0, 9, "clipped to the mask's support");
        // Two vertical edges (the horizontal ones add nothing).
        assert_eq!(r.edges.len(), 2);
        assert_eq!(r.edges[0].p0, [81.0, 1.0]);

        let mut big = mask(MaskMode::Add, rect_path(10.0, 10.0, 90.0, 90.0));
        big.feather = [100.0, 100.0];
        let masks = [big];
        let node = MaskStack::new(&masks).unwrap().plan(
            &PrimPath::new("/c/l").unwrap(),
            IRect::new(0, 0, 100, 100),
            IRect::new(0, 0, 100, 100),
            1.0,
            1.0,
            None,
        );
        let r = &node.rasters[0];
        assert_eq!(r.pixel_scale, [12.0, 12.0]);
        assert!(r.sigma[0] >= 3.0 && r.sigma[0] < 6.0, "{:?}", r.sigma);

        // Different feathers reduce each axis on its own.
        let mut wide = mask(MaskMode::Add, rect_path(10.0, 10.0, 90.0, 90.0));
        wide.feather = [100.0, 4.0];
        let masks = [wide];
        let node = MaskStack::new(&masks).unwrap().plan(
            &PrimPath::new("/c/l").unwrap(),
            IRect::new(0, 0, 100, 100),
            IRect::new(0, 0, 100, 100),
            1.0,
            1.0,
            None,
        );
        assert_eq!(node.rasters[0].pixel_scale, [12.0, 1.0]);
    }

    #[test]
    fn expansion_adds_a_round_joined_outline() {
        let mut m = mask(MaskMode::Add, rect_path(10.0, 10.0, 30.0, 30.0));
        m.expansion = 4.0;
        let masks = [m];
        let node = MaskStack::new(&masks).unwrap().plan(
            &PrimPath::new("/c/l").unwrap(),
            IRect::new(0, 0, 40, 40),
            IRect::new(0, 0, 40, 40),
            1.0,
            1.0,
            None,
        );
        let r = &node.rasters[0];
        assert_eq!(r.expansion, Expansion::Grow);
        assert!(r.outline.tiles.len() > 1);
        assert_eq!(r.outline.distance, 4.0);
        // Out to 4 px from the edges, rounded at the corners.
        let at = |x: f64, y: f64| outline_at(r, [x, y]);
        assert_eq!(at(6.5, 20.5), 1.0);
        assert_eq!(at(5.5, 20.5), 0.0);
        assert_eq!(
            at(20.5, 20.5),
            0.0,
            "the middle is the fill's, beyond reach"
        );
        assert_eq!(at(8.5, 8.5), 1.0);
        assert_eq!(at(6.5, 6.5), 0.0, "rounded corner");
    }

    /// The outline's coverage of the texel at layer pixel `p`, as `mask.wgsl`
    /// computes it.
    fn outline_at(r: &MaskRaster, p: [f64; 2]) -> f64 {
        let o = [f64::from(r.rect.x0), f64::from(r.rect.y0)];
        let t = [0, 1].map(|i| ((p[i] - o[i]) / r.pixel_scale[i]).floor() as u32);
        r.outline
            .tiles
            .iter()
            .find(|tile| {
                (tile.texels[0]..tile.texels[2]).contains(&t[0])
                    && (tile.texels[1]..tile.texels[3]).contains(&t[1])
            })
            .map_or(0.0, |tile| {
                let [first, n] = tile.segments.map(|v| v as usize);
                let segments: Vec<[f64; 4]> = r.outline.segments[first..first + n]
                    .iter()
                    .map(|s| s.map(f64::from))
                    .collect();
                outline_cov(
                    &segments,
                    f64::from(r.outline.distance),
                    r.pixel_scale,
                    t,
                    n == 0,
                )
            })
    }

    /// `outline_cov` of `mask.wgsl`.
    fn outline_cov(
        segments: &[[f64; 4]],
        distance: f64,
        ps: [f64; 2],
        texel: [u32; 2],
        full: bool,
    ) -> f64 {
        if full {
            return 1.0;
        }
        let q = [0, 1].map(|i| (f64::from(texel[i]) + 0.5) * ps[i]);
        let (d, s) = segments
            .iter()
            .map(|s| (point_segment(q, s), s))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
        let len2 = (dx * dx + dy * dy).max(1e-20);
        let t = (((q[0] - s[0]) * dx + (q[1] - s[1]) * dy) / len2).clamp(0.0, 1.0);
        let v = [q[0] - s[0] - t * dx, q[1] - s[1] - t * dy];
        let step = if d > 1e-6 {
            (ps[0] * v[0]).hypot(ps[1] * v[1]) / d
        } else {
            ps[0].max(ps[1])
        };
        let grown = distance > 0.0;
        let c = ((distance.abs() - d) / step + 0.5).clamp(0.0, 1.0);
        let n = v.map(|v| if d > 1e-6 { v.abs() / d } else { 0.0 });
        if n[0].min(n[1]) < 1e-4 {
            return if grown {
                (c * 16.0 - 1e-3).ceil() / 16.0
            } else {
                (c * 16.0 + 1e-3).floor() / 16.0
            };
        }
        let cells = if c > 0.0 && c < 1.0 {
            (n[0] + n[1]) / 32.0
        } else {
            0.0
        };
        (if grown { c + cells } else { c - cells }).clamp(0.0, 1.0)
    }

    /// A closed polygon's segments.
    fn polygon(points: &[[f64; 2]]) -> Vec<[f64; 4]> {
        (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                [a[0], a[1], b[0], b[1]]
            })
            .collect()
    }

    #[test]
    fn outline_tiles_cover_what_lies_within_the_distance() {
        // A concave star: its outward offset folds in the notches, its inward
        // one past the arms' width.
        let star: Vec<[f64; 2]> = (0..10)
            .map(|i| {
                let a = std::f64::consts::PI * f64::from(i) / 5.0;
                let r = if i % 2 == 0 { 70.0 } else { 25.0 };
                [100.0 + r * a.cos(), 90.0 + r * a.sin()]
            })
            .collect();
        let segments = polygon(&star);
        for (distance, ps) in [
            (0.4, [1.0, 1.0]),
            (6.0, [1.0, 1.0]),
            (30.0, [1.0, 1.0]),
            (30.0, [2.0, 1.0]),
            (60.0, [1.0, 1.0]),
        ] {
            let texels = [(200.0 / ps[0]) as u32, (180.0 / ps[1]) as u32];
            let o = outline(&segments, distance, ps, texels);
            let r = MaskRaster {
                mode: MaskMode::Add,
                value: [0.0, 1.0],
                expansion: Expansion::Grow,
                outline: o,
                edges: Vec::new(),
                xmax: 0.0,
                rect: IRect::new(0, 0, 200, 180),
                pixel_scale: ps,
                sigma: [0.0, 0.0],
                clip: None,
                window: [0, 0, texels[0], texels[1]],
            };
            let mut partial = 0;
            for y in 0..texels[1] {
                for x in 0..texels[0] {
                    let p = [(f64::from(x) + 0.5) * ps[0], (f64::from(y) + 0.5) * ps[1]];
                    let want = outline_cov(&segments, distance, ps, [x, y], false);
                    let got = outline_at(&r, p);
                    assert!(
                        (got - want).abs() < 1e-4,
                        "distance {distance}, scale {ps:?}, texel ({x}, {y}): {got} vs {want}"
                    );
                    partial += usize::from(want > 0.0 && want < 1.0);
                }
            }
            // Only the boundary tiles test segments.
            let tested: u32 = r
                .outline
                .tiles
                .iter()
                .filter(|t| t.segments[1] > 0)
                .map(|t| (t.texels[2] - t.texels[0]) * (t.texels[3] - t.texels[1]))
                .sum();
            assert!(partial > 0);
            assert!(
                (tested as usize) < 40 * partial.max(texels[0] as usize),
                "distance {distance}: {tested} texels tested"
            );
        }
        // Far past a small circle every texel is within reach: one covered tile.
        let circle: Vec<[f64; 2]> = (0..64)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 64.0;
                [961.0 + 129.0 * a.cos(), 540.0 + 129.0 * a.sin()]
            })
            .collect();
        let o = outline(&polygon(&circle), 2000.0, [1.0, 1.0], [1920, 1080]);
        assert_eq!(o.tiles.len(), 1);
        assert_eq!(o.tiles[0].segments, [0, 0]);
        assert!(o.segments.is_empty());
    }

    #[test]
    fn kernel_weights_sum_to_one() {
        for sigma in [0.5f32, 1.0, 3.3, 7.9] {
            let r = kernel_radius(sigma) as i32;
            let n = kernel_norm(sigma);
            let sum: f32 = (-r..=r).map(|i| bell(i as f32 / (2.0 * sigma)) * n).sum();
            assert!((sum - 1.0).abs() < 1e-5);
        }
        assert_eq!(kernel_radius(0.0), 0);
    }
}

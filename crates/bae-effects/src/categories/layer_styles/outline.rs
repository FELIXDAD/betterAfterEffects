//! The shadows, glows and bevels along a layer's outline as AE 26.2.1 draws
//! them, measured from single styles at many settings (each within 1.5 % of
//! full scale, most within 0.1 %):
//!
//! - Softer glows, shadows, satin and smooth bevels: two box filters over each
//!   other as wide as Size (whole pixels; at least 2).
//! - Spread / Choke first grows the layer by its share of Size, and the blur
//!   takes the rest. Growing, precise glows and chisels measure with AE's
//!   chamfer distance (`outline.wgsl`).
//! - A glow is divided by Range, in 255ths.
//! - A bevel is a relief Size × Depth high, lit from the light's direction;
//!   above what flat ground gets it is a highlight, below a shadow. Soften
//!   blurs the light, not the relief.
use crate::{
    EffectTarget,
    blur::{self, Edge},
    effects::image_grid,
    gpu::UniformWriter,
    params::Params,
};
use bae_render::{GpuImage, IRect, ImageAlpha, RenderError};

use super::edge::Kind;
use super::native::SHADER;

/// A style's settings, lengths in render pixels.
#[derive(Clone, Debug)]
pub(super) struct Outline {
    pub kind: Kind,
    pub color: [f32; 4],
    pub shadow_color: [f32; 4],
    pub mode: u32,
    pub shadow_mode: u32,
    pub offset: [f64; 2],
    /// How far it reaches.
    pub size: f64,
    /// The share of it the layer grows by before the blur.
    pub grow: f64,
    /// Width of the box filters; 0: none.
    pub blur: f64,
    pub gain: f32,
    pub center: bool,
    /// 1 softer or smooth, 2 precise or chisel hard, 3 chisel soft.
    pub technique: u32,
    pub noise: f32,
    pub jitter: f32,
    pub knockout: bool,
    pub bevel: Bevel,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Bevel {
    pub style: u32,
    /// Where the light comes from, seen from above, by how flat it falls.
    pub light: [f32; 2],
    /// What flat ground gets of it.
    pub level: f32,
    pub relief: f32,
    /// Width of the box filters over the light.
    pub soften: f64,
    /// Stroke Emboss: the stroke's size and position.
    pub stroke: [f32; 2],
}

impl Outline {
    fn outside(&self) -> bool {
        matches!(self.kind, Kind::DropShadow | Kind::OuterGlow)
    }
    /// It measures distances from the outline (to more than half covered
    /// texels: `true`).
    pub fn measures(&self) -> Option<bool> {
        match self.technique {
            3 => Some(true),
            2 => Some(false),
            _ => (self.grow > 0.).then_some(false),
        }
    }
    /// How far around a pixel it reads what `measures`.
    pub fn margin(&self) -> i32 {
        let [x, y] = self.offset.map(f64::abs);
        let blurs = blur::tent_margin(self.blur) + blur::tent_margin(self.bevel.soften);
        x.max(y).ceil() as i32 + blurs + 1
    }
    /// How far from the outline a distance still matters.
    pub fn reach(&self) -> i32 {
        self.size.max(self.grow).ceil() as i32 + 2
    }

    pub fn bounds(&self, r: IRect) -> IRect {
        if r.is_empty() {
            return r;
        }
        if self.kind == Kind::Bevel {
            return match self.bevel.style {
                2 | 5 => r,
                _ => r.inflate((self.size + self.bevel.soften).ceil() as i32 + 1),
            };
        }
        if !self.outside() {
            return r;
        }
        let [x, y] = self.offset;
        let moved = IRect::new(
            r.x0 + x.floor() as i32,
            r.y0 + y.floor() as i32,
            r.x1 + x.ceil() as i32,
            r.y1 + y.ceil() as i32,
        );
        r.union(&moved.inflate(self.size.ceil() as i32 + 1))
    }

    pub fn read(&self, r: IRect) -> IRect {
        if r.is_empty() {
            return r;
        }
        let distance = self.measures().map_or(0, |_| self.reach());
        r.inflate(self.margin() + distance + 1)
    }

    /// Where the stack's step for `roi` reads the blurred layer.
    fn sample(&self, roi: IRect) -> IRect {
        let near = roi.inflate(blur::tent_margin(self.bevel.soften) + 1);
        let [x, y] = self.offset;
        IRect::new(
            near.x0 - x.ceil() as i32,
            near.y0 - y.ceil() as i32,
            near.x1 - x.floor() as i32,
            near.y1 - y.floor() as i32,
        )
    }

    /// What it measures for `roi`, if it `measures`, and where: a shadow grown before it is
    /// blurred only where it comes from, which can be far from where it is drawn.
    pub fn distances(&self, roi: IRect) -> Option<(bool, IRect)> {
        let around = match self.technique {
            1 => self.sample(roi).inflate(blur::tent_margin(self.blur)),
            _ => roi.inflate(self.margin()),
        };
        self.measures().map(|half| (half, around))
    }

    /// The blur of the plain layer it needs for `roi`, that other styles may
    /// need too.
    pub fn tent(&self, roi: IRect) -> Option<(f64, IRect)> {
        (self.technique == 1 && self.grow <= 0. && self.blur > 0.)
            .then(|| (self.blur, self.sample(roi)))
    }

    /// The image whose alpha the stack's step reads: the layer grown and
    /// blurred, or with Soften the light on the bevel. Any image without one.
    /// `offsets`: what the distances are measured to, when it `measures`.
    #[allow(clippy::too_many_arguments)]
    pub fn soft(
        &self,
        target: &mut dyn EffectTarget,
        params: Params<'_>,
        source: &GpuImage,
        offsets: Option<&GpuImage>,
        tents: &mut Tents,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let soften = self.bevel.soften;
        let grid = image_grid::grid_scale(params.p, source);
        let mut image = source.clone();
        if let Some((width, region)) = self.tent(roi) {
            image = tents.get(target, params, source, width, region)?;
        } else if self.technique == 1 {
            let sample = self.sample(roi);
            if self.grow > 0. {
                let read = sample.inflate(blur::tent_margin(self.blur));
                let invert = u32::from(!self.outside());
                image = SHADER.dispatch_at(
                    "raw_values",
                    target,
                    params,
                    read,
                    source,
                    [None, offsets],
                    [9, invert],
                    |w, h| {
                        w.f32(h, self.grow as f32);
                    },
                )?;
            }
            image = tent(target, image, grid, self.blur, sample, true)?;
        }
        if soften <= 0. {
            return Ok(image);
        }
        let read = roi.inflate(blur::tent_margin(soften));
        let [_, _, geometry, light, options, _] = self.values();
        let lit = SHADER.dispatch_at(
            "raw_values",
            target,
            params,
            read,
            source,
            [Some(&image), offsets],
            [11, 0],
            |w, h| {
                soft_coords(w, 32, &image, grid);
                for (i, v) in [geometry, light, options].iter().enumerate() {
                    w.f32s(h + i * 16, v);
                }
            },
        )?;
        tent(target, lit, grid, soften, roi, false)
    }

    /// `color` to `paint` of the stack's `Op`.
    pub fn values(&self) -> [[f32; 4]; 6] {
        let b = &self.bevel;
        let bevel = self.kind == Kind::Bevel;
        [
            self.color,
            self.shadow_color,
            if bevel {
                let softened = f32::from(b.soften > 0.);
                [b.stroke[0], b.stroke[1], b.level, softened]
            } else {
                let [x, y] = self.offset.map(|v| v as f32);
                [x, y, self.gain, f32::from(self.center)]
            },
            [b.light[0], b.light[1], b.relief, 0.],
            [
                self.shadow_mode as f32,
                b.style as f32,
                self.technique as f32,
                self.size as f32,
            ],
            [
                self.noise,
                self.jitter,
                (self.size - self.grow) as f32,
                f32::from(self.knockout),
            ],
        ]
    }
}

/// Whether one image for both is no larger than one for each: not for a shadow far away and
/// what is drawn at the layer.
fn together(a: IRect, b: IRect) -> bool {
    a.union(&b).area() <= a.area() + b.area()
}

/// What the distances are measured to ([`offsets`]), each once for all the styles that need
/// it in much the same place.
#[derive(Default)]
pub(super) struct Distances(Vec<Measured>);

struct Measured {
    half: bool,
    around: IRect,
    reach: i32,
    image: Option<GpuImage>,
}

impl Distances {
    /// `style` is drawn in `roi`.
    pub fn need(&mut self, style: &Outline, roi: IRect) {
        let Some((half, around)) = style.distances(roi) else {
            return;
        };
        let reach = style.reach();
        let mut all = self.0.iter_mut();
        match all.find(|m| m.half == half && together(m.around, around)) {
            Some(m) => {
                m.around = m.around.union(&around);
                m.reach = m.reach.max(reach);
            }
            None => self.0.push(Measured {
                half,
                around,
                reach,
                image: None,
            }),
        }
    }
    /// Draws all that is needed.
    pub fn draw(
        &mut self,
        target: &mut dyn EffectTarget,
        params: Params<'_>,
        source: &GpuImage,
    ) -> Result<(), RenderError> {
        for m in &mut self.0 {
            let image = offsets(target, params, source, m.around, m.reach, m.half)?;
            m.image = Some(image);
        }
        Ok(())
    }
    /// What `style` measures for `roi`.
    pub fn of(&self, style: &Outline, roi: IRect) -> Option<&GpuImage> {
        let (half, around) = style.distances(roi)?;
        let mut all = self.0.iter();
        all.find(|m| m.half == half && m.around.contains(&around))?
            .image
            .as_ref()
    }
    /// The first there is.
    pub fn first(&self, half: bool) -> Option<&GpuImage> {
        self.0.iter().find(|m| m.half == half)?.image.as_ref()
    }
}

/// The plain layer's blurs, each once for all the styles that need it in much the same place.
#[derive(Default)]
pub(super) struct Tents(Vec<(f64, IRect, Option<GpuImage>)>);

/// The coordinates of an image of [`Outline::soft`] for `fx_sample` and its
/// like, also where it is coverage alone.
pub(super) fn soft_coords(u: &mut UniformWriter, at: usize, image: &GpuImage, grid: f64) {
    image_grid::image_coords(u, at, image, grid);
    if image.texture.format() == blur::COVERAGE {
        u.u32(at + 12, 3);
    }
}

impl Tents {
    /// A style needs the layer under a tent `width` wide in `region`.
    pub fn need(&mut self, width: f64, region: IRect) {
        let mut all = self.0.iter_mut();
        match all.find(|(w, all, _)| *w == width && together(*all, region)) {
            Some((_, all, _)) => *all = all.union(&region),
            None => self.0.push((width, region, None)),
        }
    }
    /// One of the blurs asked for with `need`, with `region` in it.
    pub fn get(
        &mut self,
        target: &mut dyn EffectTarget,
        params: Params<'_>,
        source: &GpuImage,
        width: f64,
        region: IRect,
    ) -> Result<GpuImage, RenderError> {
        let mut all = self.0.iter_mut();
        let Some((_, region, image)) = all.find(|(w, all, _)| *w == width && all.contains(&region))
        else {
            return Ok(source.clone());
        };
        if let Some(image) = image {
            return Ok(image.clone());
        }
        let grid = image_grid::grid_scale(params.p, source);
        let read = region.inflate(blur::tent_margin(width));
        let layer = coverage(target, params, source, grid, read)?;
        let blurred = tent(target, layer, grid, width, *region, true)?;
        Ok(image.insert(blurred).clone())
    }
}

/// `source`'s coverage alone, on the render grid, wherever `read` asks.
fn coverage(
    target: &mut dyn EffectTarget,
    params: Params<'_>,
    source: &GpuImage,
    grid: f64,
    read: IRect,
) -> Result<GpuImage, RenderError> {
    if source.pixel_scale == grid && source.alpha != ImageAlpha::Opaque {
        return Ok(source.clone());
    }
    let there = image_grid::pixel_rect(source.rect, 1. / grid);
    let read = read.intersect(&there);
    if read.is_empty() {
        return Ok(source.clone());
    }
    SHADER.dispatch_at(
        "raw_values",
        target,
        params,
        read,
        source,
        [],
        [12, 0],
        |_, _| {},
    )
}

/// `image` (of the render grid) under two box filters `width` wide; `alpha`:
/// only its coverage matters.
fn tent(
    target: &mut dyn EffectTarget,
    mut image: GpuImage,
    grid: f64,
    width: f64,
    roi: IRect,
    alpha: bool,
) -> Result<GpuImage, RenderError> {
    if width <= 1. {
        return Ok(image);
    }
    // The shared blur works in texels. Restore composition coordinates on its
    // result before sampling it alongside the original image.
    image.rect = image_grid::pixel_rect(image.rect, 1. / grid);
    image.pixel_scale = 1.;
    let plan = blur::plan_tent(image.rect, width, Edge::Transparent, roi);
    let coverage = alpha
        .then(|| plan.encode_coverage(target, &image))
        .flatten();
    let mut soft = coverage.unwrap_or_else(|| plan.encode(target, &image))?;
    soft.rect = image_grid::pixel_rect(soft.rect, grid);
    soft.pixel_scale *= grid;
    Ok(soft)
}

/// For every texel of `roi`, the offsets to the nearest one the layer covers
/// some of and to the nearest it leaves some of free (`half`: more or less
/// than half of), up to `reach` away.
fn offsets(
    target: &mut dyn EffectTarget,
    params: Params<'_>,
    source: &GpuImage,
    roi: IRect,
    reach: i32,
    half: bool,
) -> Result<GpuImage, RenderError> {
    let region = roi.inflate(reach);
    let mut pass = |field: Option<&GpuImage>, stage: [u32; 2]| {
        SHADER.dispatch_at(
            "raw_values",
            target,
            params,
            region,
            source,
            [None, field],
            stage,
            |w, h| {
                w.f32(h + 20 * 16, f32::from(half));
            },
        )
    };
    let mut field = pass(None, [7, 0])?;
    let mut step = (reach as u32).next_power_of_two();
    while step > 0 {
        field = pass(Some(&field), [8, step])?;
        step /= 2;
    }
    Ok(field)
}

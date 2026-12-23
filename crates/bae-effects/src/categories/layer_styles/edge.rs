use crate::{
    EffectTarget,
    blur::{self, Edge},
    effects::{image_grid, sampled::Shader},
    params::Params,
};
use bae_render::{GpuImage, IRect, RenderError};

pub(super) static SHADER: Shader = Shader {
    label: "bae.effects/layer-style-edge",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("../../shaders/layer_sampling.wgsl"),
        bae_gpu::wgsl!("../../shaders/generated_blend.wgsl"),
        bae_gpu::wgsl!("blend.wgsl"),
        bae_gpu::wgsl!("ink.wgsl"),
        bae_gpu::wgsl!("edge_ink.wgsl"),
        bae_gpu::wgsl!("edge.wgsl"),
    ],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Kind {
    DropShadow,
    InnerShadow,
    OuterGlow,
    InnerGlow,
    Bevel,
}

/// Settings in render pixels. The original silhouette remains available when
/// several styles contribute to the same layer.
pub(super) struct Shading {
    pub kind: Kind,
    pub color: [f32; 4],
    pub shadow_color: [f32; 4],
    pub offset: [f64; 2],
    pub sigma: f64,
    pub gain: f32,
    pub center: bool,
    pub light: [f32; 2],
    pub pillow: bool,
    pub mode: u32,
    pub shadow_mode: u32,
    pub bevel_style: u32,
    pub technique: u32,
    pub width: f32,
    pub noise: f32,
    pub jitter: f32,
    pub knockout: bool,
}

impl Shading {
    fn sample_rect(&self, r: IRect) -> IRect {
        if self.kind == Kind::Bevel {
            return r.inflate(1);
        }
        let [x, y] = self.offset;
        IRect::new(
            r.x0 - x.ceil() as i32,
            r.y0 - y.ceil() as i32,
            r.x1 - x.floor() as i32,
            r.y1 - y.floor() as i32,
        )
    }

    pub fn bounds(&self, r: IRect) -> IRect {
        if self.kind == Kind::Bevel && self.bevel_style != 2 && !r.is_empty() {
            return r.inflate((f64::from(self.width) + self.sigma * 3.).ceil() as i32);
        }
        if r.is_empty() || !matches!(self.kind, Kind::DropShadow | Kind::OuterGlow) {
            return r;
        }
        let [x, y] = self.offset;
        r.union(
            &IRect::new(
                r.x0 + x.floor() as i32,
                r.y0 + y.floor() as i32,
                r.x1 + x.ceil() as i32,
                r.y1 + y.ceil() as i32,
            )
            .inflate(blur::radius(self.sigma)),
        )
    }

    pub fn read(&self, r: IRect) -> IRect {
        if r.is_empty() {
            return r;
        }
        let plan = blur::plan_gaussian(
            IRect::EMPTY,
            [self.sigma; 2],
            Edge::Transparent,
            self.sample_rect(r),
        );
        r.union(&plan.read).inflate(if self.technique > 1 {
            self.width.ceil() as i32 + 1
        } else {
            0
        })
    }

    /// The silhouette of `source`, blurred, wherever `roi` reads it.
    pub fn soft_alpha(
        &self,
        target: &mut dyn EffectTarget,
        params: Params<'_>,
        source: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if blur::radius(self.sigma) <= 0 {
            return Ok(source.clone());
        }
        let grid = image_grid::grid_scale(params.p, source);
        let sample = self.sample_rect(roi);
        let mut alpha = source.clone();
        if source.pixel_scale != grid || source.alpha == bae_render::ImageAlpha::Opaque {
            let read = self
                .read(roi)
                .intersect(&image_grid::pixel_rect(source.rect, 1. / grid));
            alpha = SHADER.dispatch(target, params, read, source, [], [5, 0])?;
        }
        // The shared blur works in texels. Restore composition coordinates
        // on its result before sampling it alongside the original image.
        alpha.rect = image_grid::pixel_rect(alpha.rect, 1. / grid);
        alpha.pixel_scale = 1.;
        let mut soft = blur::plan_gaussian(alpha.rect, [self.sigma; 2], Edge::Transparent, sample)
            .encode(target, &alpha)?;
        soft.rect = image_grid::pixel_rect(soft.rect, grid);
        soft.pixel_scale *= grid;
        Ok(soft)
    }

    /// `color` to `paint` of the shaders' `Op`.
    pub fn values(&self) -> [[f32; 4]; 6] {
        [
            self.color,
            self.shadow_color,
            [
                self.offset[0] as f32,
                self.offset[1] as f32,
                self.gain,
                f32::from(self.center),
            ],
            [
                self.light[0],
                self.light[1],
                f32::from(self.pillow),
                self.mode as f32,
            ],
            [
                self.shadow_mode as f32,
                self.bevel_style as f32,
                self.technique as f32,
                self.width,
            ],
            [self.noise, self.jitter, 0., f32::from(self.knockout)],
        ]
    }

    /// The shading over `source` itself.
    pub fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: Params<'_>,
        source: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(source.clone());
        }
        let soft = self.soft_alpha(target, params, source, roi)?;
        SHADER.dispatch_at(
            "main",
            target,
            params,
            roi,
            source,
            [Some(&soft)],
            [self.kind as u32, 0],
            |u, header| {
                // These slots follow the definition's parameters in the shared uniform.
                for (i, value) in self.values().iter().enumerate() {
                    u.f32s(header + (200 + i) * 16, value);
                }
            },
        )
    }
}

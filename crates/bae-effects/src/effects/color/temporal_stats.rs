use bae_model::Time;
use bae_render::{EffectParams, GpuImage, IRect, RenderError, effect::LayerDependency};

use crate::{EffectTarget, effects::temporal::before_effect, gpu::UniformWriter};

const MAX_FRAMES_PER_SIDE: i64 = 48;
/// Pixels measured per submission: up to 600 pictures are, and none may take a
/// slow GPU long.
const PART: u64 = 32_000_000;

/// How a frame's levels are changed, and its histogram.
#[derive(Clone)]
pub(super) struct Levels {
    pub map: GpuImage,
    /// The texels of `map`.
    pub width: u32,
    pub histogram: GpuImage,
    /// Where in that image it starts.
    pub histogram_at: u32,
    /// What the difference of two histograms counts: 1, or half of it in
    /// Shadow/Highlight.
    pub apart: f32,
}

pub(super) struct Smoothing([Vec<LayerDependency>; 2]);

impl Smoothing {
    /// (Scene Detect makes no difference in AE 26.2.1.)
    pub(super) fn new(p: &EffectParams<'_>, seconds: f64) -> Self {
        let half = Time::from_seconds(seconds * 0.5 * p.layer_time_scale.abs());
        let radius = (half.as_seconds() * p.frame_rate.as_f64()).round() as i64;
        // Wide windows sample uniformly, the adjacent frames first.
        let stride = ((radius + MAX_FRAMES_PER_SIDE - 1) / MAX_FRAMES_PER_SIDE).max(1);
        Self([-1, 1].map(|direction| {
            let distances = (1..=radius).step_by(stride as usize);
            distances
                .filter_map(|distance| {
                    let time = p.comp_time + p.frame_rate.frame_to_time(direction * distance);
                    before_effect(p, time)
                })
                .collect()
        }))
    }

    pub(super) fn dependencies(self) -> Vec<LayerDependency> {
        self.0.into_iter().flatten().collect()
    }

    /// The levels of a frame smoothed over the window as AE smooths those of
    /// Auto Levels, Auto Contrast, Auto Color and Shadow/Highlight
    /// (`smooth_levels.wgsl`).
    pub(super) fn follow(
        &self,
        target: &mut dyn EffectTarget,
        own: Levels,
        mut measure: impl FnMut(&mut dyn EffectTarget, &GpuImage) -> Result<Levels, RenderError>,
    ) -> Result<GpuImage, RenderError> {
        let width = own.width;
        let mut u = UniformWriter::with_size(super::LEVELS_BYTES);
        u.u32(0, width).u32(4, own.histogram_at).f32(12, own.apart);
        let pace = bae_gpu::Pace::default();
        let mut measured = 0;
        let mut ends = Vec::with_capacity(2);
        for side in &self.0 {
            let mut so_far: Option<GpuImage> = None;
            let mut nearer = own.clone();
            for dep in side {
                let Some(image) = target.effect_layer(dep).cloned() else {
                    continue;
                };
                let further = measure(target, &image)?;
                let next = target.allocate(IRect::from_size(width + 1, 1), 1.)?;
                u.u32(8, u32::from(so_far.is_some()));
                let inputs = [
                    so_far.as_ref().unwrap_or(&own.map),
                    &nearer.map,
                    &nearer.histogram,
                    &further.histogram,
                ];
                super::dispatch(target, "follow_levels", &u, &inputs, &next, [width + 1, 1])?;
                (so_far, nearer) = (Some(next), further);
                measured += image.rect.area();
                if measured > PART {
                    target.flush_part(&pace)?;
                    measured = 0;
                }
            }
            ends.push((so_far, nearer.map));
        }
        let [(before, first), (after, last)] = &ends[..] else {
            unreachable!("two sides")
        };
        u.u32(
            8,
            u32::from(before.is_some()) | (u32::from(after.is_some()) << 1),
        );
        let out = target.allocate(IRect::from_size(width, 1), 1.)?;
        let inputs = [
            before.as_ref().unwrap_or(first),
            first,
            after.as_ref().unwrap_or(last),
            last,
        ];
        super::dispatch(target, "join_levels", &u, &inputs, &out, [width, 1])?;
        Ok(out)
    }
}

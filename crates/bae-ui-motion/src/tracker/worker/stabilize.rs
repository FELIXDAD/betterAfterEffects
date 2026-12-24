use super::*;
use bae_model::effect::stabilizer::CELLS;
use bae_motion::{camera_track, tracker::picture_motion::PictureMotion};
use std::collections::VecDeque;

/// The camera's motion in each of nine parts of the layer, from features
/// followed through the shot.
impl Analysis<'_> {
    pub(super) fn stabilize(
        &self,
        quality: i64,
        picture: &mut impl FnMut(Time) -> Result<Image, String>,
        mut emit: impl FnMut(Frame) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.lo >= self.hi {
            return Err("No visible frames to analyze".into());
        }
        // Fast Analysis without Detailed Analysis.
        let few = quality == 2;
        let mut path = [DVec2::ZERO; CELLS];
        // Frames whose measurements are on their way: time, where the middle
        // of the picture is on the layer, and its pixels' size there.
        let mut pending = VecDeque::new();
        let mut middle = None;
        let mut motion = None;
        let mut place = |measured: Option<Vec<camera_track::Sample>>,
                         motion: &mut Option<PictureMotion>,
                         pending: &mut VecDeque<(Time, DVec2, f64)>| {
            let Some(samples) = measured else {
                return Ok(false);
            };
            let (time, center, scale) = pending.pop_front().expect("a frame per measurement");
            // (Where a shape or type is depends on what is in it.)
            let whole = center - middle.replace(center).unwrap_or(center);
            let motion = motion.as_mut().expect("a shot under way");
            for (at, step) in path.iter_mut().zip(motion.step(&samples)) {
                *at += step * scale + whole;
            }
            let points = path.iter().map(|at| Sample {
                center: at.to_array(),
                confidence: 100.,
                attach: None,
            });
            let points = points.collect();
            emit(Frame { time, points })?;
            Ok::<_, String>(true)
        };
        let mut shot: Option<super::super::features::Shot<'_>> = None;
        let mut time = self.lo;
        while time < self.hi {
            if self.stop.load(Ordering::Relaxed) {
                return Err("Analysis cancelled".into());
            }
            let image = picture(time)?;
            let texture = image.texture();
            let size = [texture.width(), texture.height()];
            if shot.as_ref().is_none_or(|shot| shot.size != size) {
                // Type and shapes grow; footage and comps stay as they are.
                if let Some(mut shot) = shot.take() {
                    while place(shot.next()?, &mut motion, &mut pending)? {}
                }
                let features = &self.gpu.features;
                shot = Some(features.start(&self.gpu.gpu, size, !few));
                motion = Some(PictureMotion::new(size));
            }
            let center = DVec2::new(size[0].into(), size[1].into()) * 0.5 * image.size;
            pending.push_back((time, center + image.origin, image.size));
            let measured = shot.as_mut().expect("started").push(texture)?;
            place(measured, &mut motion, &mut pending)?;
            time += self.stride;
        }
        if let Some(mut shot) = shot {
            while place(shot.next()?, &mut motion, &mut pending)? {}
        }
        Ok(())
    }
}

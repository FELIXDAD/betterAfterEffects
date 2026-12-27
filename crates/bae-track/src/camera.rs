//! The camera a shot was taken with: features followed through its pictures
//! ([`measure`]), and the cameras that explain them ([`camera_track::solve`]).
use crate::{
    Input,
    worker::{FrameInput, pictures},
};
use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::{
    camera_track::{self, Settings},
    query,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
    mpsc,
};

/// How many of the frames are measured; none are left when it solves.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU32,
    pub frames: AtomicU32,
    /// Solves again from what an earlier analysis measured.
    pub again: AtomicBool,
}
impl Progress {
    /// How many are measured, of how many.
    pub fn read(&self) -> (u32, u32) {
        let done = self.done.load(Ordering::Relaxed);
        (done, self.frames.load(Ordering::Relaxed))
    }
    pub fn measuring(&self) -> bool {
        let (done, frames) = self.read();
        !self.again.load(Ordering::Relaxed) && (frames == 0 || done < frames)
    }
    pub fn label(&self) -> &'static str {
        if self.again.load(Ordering::Relaxed) {
            "Solving camera"
        } else if self.measuring() {
            "Analyzing in background (step 1 of 2)"
        } else {
            "Solving camera (step 2 of 2)"
        }
    }
}

/// A running analysis; dropped, it stops.
pub struct Job {
    pub stop: Arc<AtomicBool>,
    pub progress: Arc<Progress>,
    /// What `camera_tracker.record` takes, or why there is no camera.
    pub result: mpsc::Receiver<Result<serde_json::Value, String>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts to look for the camera of the layer the 3D Camera Tracker `effect` is
/// on; `wake` is called when a step is done.
pub fn launch(
    stage: &Stage,
    input: Input,
    effect: &PrimPath,
    settings: Settings,
    wake: impl Fn() + Send + 'static,
) -> Result<Job, String> {
    let comp = query::owning_comp(stage, effect).ok_or("Missing composition")?;
    let info = query::comp_info(stage, &comp).ok_or("Missing composition")?;
    // Known to fail before the frames are analyzed.
    settings.zoom(info.width)?;
    let source = query::owning_layer(stage, effect).ok_or("Missing motion source")?;
    let effect = effect.clone();
    let read = stage.snapshot_reader();
    let (send, result) = mpsc::channel();
    let job = Job {
        stop: Arc::default(),
        progress: Arc::default(),
        result,
    };
    let (stopped, counted) = (job.stop.clone(), job.progress.clone());
    std::thread::Builder::new()
        .name("camera-tracker".into())
        .spawn(move || {
            let _working = bae_platform::background::Working::begin();
            if input.behind {
                bae_gpu::warm_up::lower_priority();
            }
            let run = || {
                let stage = read().map_err(|e| e.to_string())?;
                let prepare = |solution: camera_track::Solution| {
                    if stopped.load(Ordering::Relaxed) {
                        return Err("Tracking stopped".into());
                    }
                    let record = camera_track::Recording::prepare(&stage, &effect, &solution)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(record).map_err(|e| e.to_string())
                };
                // Without the points it was found with it is measured again.
                if let Ok(prior) = camera_track::attach::solution(&stage, &effect)
                    && (prior.kept.is_some() || prior.frames.iter().any(|f| !f.samples.is_empty()))
                    && prior.settings.detailed == settings.detailed
                    && (prior.settings != settings
                        || stage
                            .prim(&effect)
                            .and_then(|p| query::static_value(&p, "tracker:needs_solve"))
                            == Some(Value::Bool(true)))
                {
                    counted.again.store(true, Ordering::Relaxed);
                    wake();
                    let kept = prior.kept;
                    let frames = prior
                        .frames
                        .into_iter()
                        .map(|f| camera_track::Measurements {
                            time: f.time,
                            samples: f.samples,
                            layer_from_comp: f.layer_from_comp,
                        })
                        .collect();
                    let mut solved = camera_track::solve(prior.size, frames, settings, || {
                        stopped.load(Ordering::Relaxed)
                    })?;
                    solved.kept = kept;
                    return prepare(solved);
                }
                let (size, frames) = measure(
                    &stage,
                    &source,
                    settings.detailed,
                    &input,
                    &stopped,
                    &counted,
                )?;
                wake();
                camera_track::solve(size, frames, settings, || stopped.load(Ordering::Relaxed))
                    .and_then(prepare)
            };
            let _ = send.send(run());
            wake();
        })
        .map_err(|e| e.to_string())?;
    Ok(job)
}

/// Step 1: where the features of `source` are in every frame, in pixels from
/// the middle of its composition, whose size is returned too.
pub fn measure(
    stage: &bae_model::Stage,
    source: &PrimPath,
    detailed: bool,
    input: &Input,
    stop: &AtomicBool,
    progress: &Progress,
) -> Result<([u32; 2], Vec<camera_track::Measurements>), String> {
    use bae_anim::glam::DVec2;
    let comp = query::owning_comp(stage, source).ok_or("Missing composition")?;
    let info = query::comp_info(stage, &comp).ok_or("Missing composition")?;
    let duration = info.frame_duration().0.max(1);
    let times = frame_times(stage, source, &info);
    let count = times.clone().count() as u32;
    progress.frames.store(count, Ordering::Relaxed);
    let ready = &*input.gpu;
    let mut slot = ready.renderer();
    let renderer = &mut *slot;
    input.provide(renderer);
    let mut picture = pictures(
        renderer,
        FrameInput {
            stage,
            comp: &comp,
            source,
            duration,
            fields: false,
            // Matched at half that size anyway.
            most: crate::features::FINE,
            project: input.project.as_deref(),
            alone: input.alone,
            stop,
        },
    );
    let comp_center = DVec2::new(info.width as f64, info.height as f64) * 0.5;
    let mut frames: Vec<camera_track::Measurements> = Vec::new();
    // Frames whose measurements are on their way: time, layer to comp, where
    // the middle of the picture is on the layer, and its pixels' size there.
    let mut pending = std::collections::VecDeque::new();
    let mut place = |measured: Option<Vec<camera_track::Sample>>,
                     pending: &mut std::collections::VecDeque<_>| {
        let Some(mut samples) = measured else {
            return false;
        };
        let (time, placement, center, scale): (Time, bae_anim::glam::DAffine2, DVec2, f64) =
            pending.pop_front().expect("a frame per measurement");
        for sample in &mut samples {
            sample.pixel = (placement.transform_point2(sample.xy() * scale + center) - comp_center)
                .as_vec2()
                .to_array();
        }
        frames.push(camera_track::Measurements {
            time,
            samples,
            layer_from_comp: placement.inverse().to_cols_array(),
        });
        progress.done.store(frames.len() as u32, Ordering::Relaxed);
        true
    };
    let mut shot: Option<crate::features::Shot<'_>> = None;
    for t in times {
        if stop.load(Ordering::Relaxed) {
            return Err("Tracking stopped".into());
        }
        let image = picture(Time(t))?;
        let texture = image.texture();
        let size = [texture.width(), texture.height()];
        if image.placement.matrix2.determinant().abs() < 1e-10 {
            return Err("Tracked layer has zero scale".into());
        }
        let shot = shot.get_or_insert_with(|| ready.features.start(&ready.gpu, size, detailed));
        if shot.size != size {
            return Err("Track points changed size during analysis".into());
        }
        let middle = DVec2::new(size[0] as f64, size[1] as f64) * 0.5 * image.size;
        pending.push_back((Time(t), image.placement, middle + image.origin, image.size));
        let measured = shot.push(texture)?;
        place(measured, &mut pending);
    }
    if let Some(shot) = &mut shot {
        while place(shot.oldest()?, &mut pending) {}
    }
    Ok(([info.width, info.height], frames))
}
/// The comp frames `layer` shows in.
pub fn frame_times(
    stage: &bae_model::Stage,
    layer: &PrimPath,
    info: &query::CompInfo,
) -> std::iter::StepBy<std::ops::Range<i64>> {
    let duration = info.frame_duration().0.max(1);
    let timing = query::layer_timing(stage, layer);
    let lo = timing.in_point.min(timing.out_point).0.max(0);
    let hi = timing.in_point.max(timing.out_point).min(info.duration).0;
    ((lo + duration - 1) / duration * duration..hi).step_by(duration as usize)
}

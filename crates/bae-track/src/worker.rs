//! An analysis in a thread of its own: it renders the layer frame by frame,
//! follows what it is told to in the pictures, and says of every frame where it is.
pub mod mask;
mod stabilize;
use crate::{Input, gpu::Region};
use bae_anim::{Evaluator, glam::DVec2};
use bae_gpu::wgpu;
use bae_model::{PrimPath, Stage, Time, Value};
use bae_motion::{
    query,
    tracker::{self, Frame, Sample},
};
use bae_render::{
    AnimEvaluator, OutputAlpha, OutputTarget, RenderPurpose, RenderRequest, Resolution,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver},
};

pub enum Update {
    Frame(Frame),
    /// Track Mask: the masks' paths at a frame, and how much what is in them looks
    /// as it did a frame before (0 to 100, the least of them).
    Mask(Time, Vec<(PrimPath, bae_model::BezierPath)>, f64),
    End(Result<(), String>),
}

/// A running analysis; dropped, it stops.
pub struct Job {
    pub updates: Receiver<Update>,
    pub stop: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub enum Mode {
    /// The points of a tracker, from `start` on.
    Point {
        start: Time,
        step: i32,
        single: bool,
    },
    Stabilize(i64),
    /// Track Mask: the masks (one layer's) and their paths at `start`.
    Mask {
        masks: Vec<(PrimPath, bae_model::BezierPath)>,
        method: mask::MaskMethod,
        start: Time,
        step: i32,
        single: bool,
    },
}

/// Starts to follow `tracker` (a tracker, a mask or a stabilizer) of `stage`;
/// `wake` is called whenever there is an update.
pub fn launch(
    stage: &Stage,
    input: Input,
    tracker: &PrimPath,
    mode: Mode,
    wake: impl Fn() + Send + 'static,
) -> Result<Job, String> {
    let source = query::owning_layer(stage, tracker).ok_or("Missing motion source")?;
    let comp = query::owning_comp(stage, &source).ok_or("Missing composition")?;
    let snapshot = stage.snapshot_reader();
    let (tx, updates) = mpsc::channel();
    let job = Job {
        updates,
        stop: Arc::default(),
    };
    let stop = job.stop.clone();
    let tracker = tracker.clone();
    std::thread::Builder::new()
        .name("motion-tracker".into())
        .spawn(move || {
            let _working = bae_platform::background::Working::begin();
            if input.behind {
                bae_gpu::warm_up::lower_priority();
            }
            let gpu = input.gpu.clone();
            let result = (|| {
                let stage = snapshot().map_err(|e| e.to_string())?;
                let mut renderer = gpu.renderer();
                let renderer = &mut *renderer;
                input.provide(renderer);
                let info = query::comp_info(&stage, &comp).ok_or("Missing composition")?;
                let duration = info.frame_duration().0;
                let fields =
                    tracker::setting(&stage, &tracker, "track_fields") == Some(Value::Bool(true));
                let mut picture = pictures(
                    renderer,
                    FrameInput {
                        stage: &stage,
                        comp: &comp,
                        source: &source,
                        duration,
                        fields,
                        most: u32::MAX,
                        project: input.project.as_deref(),
                        alone: input.alone,
                        stop: &stop,
                    },
                );
                let timing = query::layer_timing(&stage, &source);
                let lo = timing.in_point.min(timing.out_point).max(Time::ZERO);
                let hi = timing.in_point.max(timing.out_point).min(info.duration);
                let (start, step, single) = match mode {
                    Mode::Point {
                        start,
                        step,
                        single,
                    }
                    | Mode::Mask {
                        start,
                        step,
                        single,
                        ..
                    } => (start, step, single),
                    Mode::Stabilize(_) => (lo, 1, false),
                };
                let stride = Time(duration * i64::from(step) / if fields { 2 } else { 1 });
                let run = Analysis {
                    stage: &stage,
                    tracker: &tracker,
                    gpu: &gpu,
                    start,
                    stride,
                    lo,
                    hi,
                    single,
                    stop: &stop,
                };
                let emit = |frame| {
                    tx.send(Update::Frame(frame))
                        .map_err(|_| "Tracker closed".to_owned())?;
                    wake();
                    Ok(())
                };
                match mode {
                    Mode::Stabilize(quality) => run.stabilize(quality, &mut picture, emit),
                    Mode::Point { .. } => run.track(&mut picture, emit),
                    Mode::Mask { masks, method, .. } => {
                        run.track_masks(&masks, method, &mut picture, |time, paths, sure| {
                            tx.send(Update::Mask(time, paths, sure))
                                .map_err(|_| "Tracker closed".to_owned())?;
                            wake();
                            Ok(())
                        })
                    }
                }
            })();
            gpu.matcher.release();
            let _ = tx.send(Update::End(result));
            wake();
        })
        .map_err(|e| e.to_string())?;
    Ok(job)
}
/// How a Warp Stabilizer is to be analyzed, for [`Mode::Stabilize`] and
/// `tracker.record_stabilization`: 1 for its Detailed Analysis, 2 for Fast.
pub fn quality(stage: &Stage, effect: &PrimPath) -> i64 {
    let on = |id: u32, usual: bool| {
        let value = stage
            .prim(effect)
            .and_then(|p| p.value(&bae_model::effect::param_attr(id)).cloned());
        value
            .and_then(|v| v.as_bool().or_else(|| v.as_f64().map(|n| n != 0.)))
            .unwrap_or(usual)
    };
    i64::from(on(36, false)) + 2 * i64::from(on(308, true))
}
/// Output targets the analysis keeps beyond those its images hold.
pub struct FrameInput<'a> {
    pub stage: &'a Stage,
    pub comp: &'a PrimPath,
    pub source: &'a PrimPath,
    pub duration: i64,
    pub fields: bool,
    /// Pictures longer than this may come at half their size.
    pub most: u32,
    /// Where the project is, to find its footage from.
    pub project: Option<&'a std::path::Path>,
    pub alone: crate::Alone,
    pub stop: &'a AtomicBool,
}

pub fn pictures<'a>(
    renderer: &'a mut bae_render::Renderer,
    input: FrameInput<'a>,
) -> impl FnMut(Time) -> Result<Image, String> + 'a {
    let FrameInput {
        stage,
        comp,
        source,
        duration,
        fields,
        most,
        project,
        alone,
        stop,
    } = input;
    let mut eval = Evaluator::new();
    let mut anim = AnimEvaluator::new(None)
        .with_assets(bae_render::AssetFiles::open(project))
        .with_purpose(RenderPurpose::Preview);
    // The frames' 8-bit targets: one no image holds any more is
    // rendered into again instead of allocating a whole layer.
    let mut targets: Vec<Arc<OutputTarget>> = Vec::new();
    move |time: Time| -> Result<Image, String> {
        let phase = time.0.rem_euclid(duration);
        let field = if fields {
            1 + u32::from(phase >= duration / 2)
        } else {
            0
        };
        let time = if fields { Time(time.0 - phase) } else { time };
        let comp = eval
            .evaluate_comp(stage, comp, time)
            .map_err(|e| e.to_string())?;
        let (one, min) = alone(&comp, source).ok_or("Missing motion source")?;
        let rc = anim.convert(stage, &one, 0).map_err(|e| e.to_string())?;
        let resolution = if rc.width.max(rc.height) > most {
            Resolution::Half
        } else {
            Resolution::Full
        };
        let request = RenderRequest {
            resolution,
            ..RenderRequest::full()
        };
        let (frame, target) = loop {
            if stop.load(Ordering::Relaxed) {
                return Err("Tracking stopped".into());
            }
            let free = targets
                .iter()
                .position(|t| Arc::strong_count(t) == 1)
                .and_then(|i| Arc::try_unwrap(targets.swap_remove(i)).ok());
            // The frame and its conversion in one submission.
            let (frame, target) = renderer
                .render_frame_output(&rc, &request, None, OutputAlpha::Straight, free)
                .map_err(|e| e.to_string())?;
            // A warning (a missing effect or footage) still leaves a
            // frame to track, as in AE; only errors stop the analysis.
            for warning in &frame.warnings {
                tracing::debug!("tracking: {warning}");
            }
            let target = Arc::new(target);
            targets.push(target.clone());
            if !frame.incomplete {
                break (frame, target);
            }
            drop(target);
            std::thread::sleep(std::time::Duration::from_millis(16));
        };
        // Keep a few spare targets at most.
        while targets.len() > MAX_TARGETS
            && let Some(i) = targets.iter().position(|t| Arc::strong_count(t) == 1)
        {
            targets.swap_remove(i);
        }
        let origin = min
            + DVec2::new(
                f64::from(frame.image.rect.x0),
                f64::from(frame.image.rect.y0),
            ) * f64::from(resolution.factor());
        Ok(Image {
            id: PICTURES.fetch_add(1, Ordering::Relaxed),
            target,
            placement: {
                let m = comp.layer(source).expect("isolated layer").world_matrix;
                bae_anim::glam::DAffine2::from_cols(
                    m.x_axis.truncate().truncate(),
                    m.y_axis.truncate().truncate(),
                    m.w_axis.truncate().truncate(),
                )
            },
            origin,
            size: f64::from(resolution.factor()),
            field,
        })
    }
}

const MAX_TARGETS: usize = 4;
/// Pictures so far ([`Image::id`]).
static PICTURES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct Image {
    /// No other picture has it: `target` is drawn into again after this one.
    id: u64,
    pub placement: bae_anim::glam::DAffine2,
    target: Arc<OutputTarget>,
    pub origin: DVec2,
    /// Layer pixels per pixel of the picture.
    pub size: f64,
    field: u32,
}

impl Image {
    pub fn texture(&self) -> &wgpu::Texture {
        self.target.view().texture()
    }
}
struct Point {
    path: PrimPath,
    center: DVec2,
    velocity: DVec2,
    reference: Image,
    ref_center: DVec2,
}
struct Analysis<'a> {
    stage: &'a Stage,
    tracker: &'a PrimPath,
    gpu: &'a crate::gpu::Ready,
    start: Time,
    stride: Time,
    lo: Time,
    hi: Time,
    single: bool,
    stop: &'a AtomicBool,
}
impl Analysis<'_> {
    fn track(
        &self,
        picture: &mut impl FnMut(Time) -> Result<Image, String>,
        mut emit: impl FnMut(Frame) -> Result<(), String>,
    ) -> Result<(), String> {
        let stage = self.stage;
        let tracker = self.tracker;
        let get = |k| tracker::setting(stage, tracker, k);
        let token = |k| {
            get(k)
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default()
        };
        let channel = match token("channel").as_str() {
            "rgb" => 0,
            "saturation" => 2,
            _ => 1,
        };
        let enhance = match token("enhance").as_str() {
            "blur" => 1,
            "sharpen" => 2,
            _ => 0,
        };
        let adapt = get("adapt") == Some(Value::Bool(true));
        let sub = get("subpixel") == Some(Value::Bool(true));
        let low = token("low_confidence");
        let threshold = get("threshold").and_then(|v| v.as_f64()).unwrap_or(80.0);
        let mut t = self.start;
        if t < self.lo || t >= self.hi || t + self.stride < self.lo || t + self.stride >= self.hi {
            return Err("No frame in this direction".into());
        }
        let mut previous = picture(t)?;
        let value = |p: &PrimPath, k, time| {
            tracker::vector_at(stage, p, k, time)
                .map(DVec2::from)
                .ok_or_else(|| format!("Missing {k}"))
        };
        let mut pts = Vec::new();
        let mut seed = Vec::new();
        for path in tracker::points(stage, tracker) {
            let center = value(&path, "feature_center", t)?;
            seed.push(Sample {
                center: center.to_array(),
                confidence: 100.,
                attach: Some((center + value(&path, "attach_offset", t)?).to_array()),
            });
            pts.push(Point {
                path,
                center,
                velocity: DVec2::ZERO,
                reference: previous.clone(),
                ref_center: center,
            });
        }
        let mut initial = Some(Frame {
            time: t,
            points: seed,
        });
        let shown = |t: Time| (self.lo..self.hi).contains(&t);
        let mut ahead = None;
        while !self.stop.load(Ordering::Relaxed) {
            let next = t + self.stride;
            if !shown(next) {
                break;
            }
            let image = ahead.take().unwrap_or_else(|| picture(next))?;
            let mut regions = Vec::new();
            let fallback = low == "adapt" && !adapt && t != self.start;
            for alternate in 0..=usize::from(fallback) {
                for p in &pts {
                    let (reference, center) = if alternate == 1 {
                        (&previous, p.center)
                    } else {
                        (&p.reference, p.ref_center)
                    };
                    let grid = |v: DVec2| v.round().as_ivec2().to_array();
                    let size = |k| {
                        value(&p.path, k, t).map(|v| {
                            v.round()
                                .clamp(
                                    DVec2::splat(2.),
                                    DVec2::new(
                                        f64::from(image.texture().width().max(2)),
                                        f64::from(image.texture().height().max(2)),
                                    ),
                                )
                                .as_uvec2()
                                .to_array()
                        })
                    };
                    regions.push(Region {
                        reference: reference.texture(),
                        picture: Some(reference.id),
                        field: reference.field,
                        center: grid(center - reference.origin),
                        search_center: grid(
                            p.center + value(&p.path, "search_offset", t)? - image.origin,
                        ),
                        feature: size("feature_size")?,
                        search: size("search_size")?,
                    });
                }
            }
            let options = crate::gpu::Options {
                channel,
                subpixel: sub,
                field: image.field,
                radius: get("enhance_radius")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.0)
                    .round()
                    .clamp(1., 32.) as u32,
                enhance,
            };
            let device = &*self.gpu.gpu;
            let matcher = &self.gpu.matcher;
            let matching = matcher.begin(device, image.texture(), &regions, options)?;
            // The next frame decodes while this one is matched.
            if !self.single && shown(next + self.stride) {
                ahead = Some(picture(next + self.stride));
            }
            let matches = matcher.finish(device, matching)?;
            let mut samples = Vec::new();
            let n = pts.len();
            for (i, p) in pts.iter_mut().enumerate() {
                let mut hit = matches[i];
                if hit[2] as f64 * 100. < threshold && fallback {
                    p.reference = previous.clone();
                    p.ref_center = p.center;
                    hit = matches[n + i];
                }
                let confidence = f64::from(hit[2]).clamp(0., 1.) * 100.;
                if confidence < threshold && low == "stop" {
                    return Err("Tracking stopped below the confidence threshold".into());
                }
                let predicted = confidence < threshold && low == "extrapolate";
                let center = if predicted {
                    p.center + p.velocity
                } else if hit[2] < -1. {
                    p.center
                } else {
                    let reference = p.ref_center - p.reference.origin;
                    let fraction = reference - reference.round();
                    image.origin + DVec2::new(f64::from(hit[0]), f64::from(hit[1])) + fraction
                };
                let attach = if predicted {
                    None
                } else {
                    Some((center + value(&p.path, "attach_offset", next)?).to_array())
                };
                samples.push(Sample {
                    center: center.to_array(),
                    confidence,
                    attach,
                });
                p.velocity = center - p.center;
                p.center = center;
                if adapt {
                    p.reference = image.clone();
                    p.ref_center = center;
                }
            }
            if let Some(seed) = initial.take() {
                emit(seed)?;
            }
            emit(Frame {
                time: next,
                points: samples,
            })?;
            t = next;
            let image_field = image.field;
            previous = image;
            if self.single && (image_field == 0 || image_field == 1) {
                break;
            }
        }
        Ok(())
    }
}

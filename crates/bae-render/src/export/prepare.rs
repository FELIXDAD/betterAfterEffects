//! Bound CPU lookahead independently of GPU memory. Each lane owns one
//! evaluator (including its expression caches). The submitter consumes the
//! frames in order. They are evaluated up to a second before they are drawn:
//! what footage they show is known then and can be ready ([`Coming`]).
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, Scope};

use super::{CompEvaluator, ExportJob, RenderError};
use crate::footage::Coming;
use crate::{LayerContent, RenderComp};

pub(super) struct Prepared {
    pub comp: RenderComp,
    pub warnings: Vec<String>,
    pub samples: Arc<bae_anim::ImageSamples>,
}

/// Frames evaluated ahead at most, and layers in all of them together: a comp of ten
/// thousand has only as many frames ahead as there are lanes.
const FRAMES: usize = 24;
const LAYERS: usize = 24_000;

/// How far the export is, and how far the lanes may go beyond that.
struct Progress {
    /// The frame drawn next; the largest number once the export has ended.
    drawn: Mutex<usize>,
    moved: Condvar,
    ahead: AtomicUsize,
}

impl Progress {
    fn set(&self, drawn: usize) {
        *self.drawn.lock().unwrap() = drawn;
        self.moved.notify_all();
    }

    /// Waits until frame `index` may be evaluated: no more once the export has ended.
    fn reaches(&self, index: usize) -> bool {
        let mut drawn = self.drawn.lock().unwrap();
        loop {
            if *drawn == usize::MAX {
                return false;
            }
            if index <= *drawn + self.ahead.load(Ordering::Relaxed) {
                return true;
            }
            drawn = self.moved.wait(drawn).unwrap();
        }
    }
}

type Lane = Receiver<Result<Prepared, RenderError>>;

/// The frames of an export, evaluated ahead.
pub(super) struct Frames {
    lanes: Vec<Lane>,
    progress: Arc<Progress>,
    /// Until the export has ended: the lanes are done before the last pictures are ready.
    coming: Arc<Coming>,
}

impl Frames {
    /// Nobody evaluates them ahead.
    pub(super) fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    /// Frame `index`, which comes after the one asked for before; `None` when its lane
    /// has ended.
    pub(super) fn frame(&self, index: usize) -> Option<Result<Prepared, RenderError>> {
        self.progress.set(index);
        self.lanes[index % self.lanes.len()].recv().ok()
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        self.progress.set(usize::MAX);
    }
}

fn layers(comp: &RenderComp) -> usize {
    let inner = comp.layers.iter().map(|layer| match &layer.content {
        LayerContent::Comp(inner) => layers(inner),
        _ => 0,
    });
    comp.layers.len() + inner.sum::<usize>()
}

pub(super) fn workers<'s, 'env>(
    scope: &'s Scope<'s, 'env>,
    evaluator: &dyn CompEvaluator,
    job: &ExportJob<'env>,
    depth: usize,
    coming: Coming,
) -> Result<Frames, RenderError> {
    let count = thread::available_parallelism()
        .map_or(1, usize::from)
        .saturating_sub(1)
        .min(depth)
        .min(job.times.len());
    let mut frames = Frames {
        lanes: Vec::new(),
        progress: Arc::new(Progress {
            drawn: Mutex::new(0),
            moved: Condvar::new(),
            ahead: AtomicUsize::new(FRAMES),
        }),
        coming: Arc::new(coming),
    };
    if count < 2 {
        return Ok(frames);
    }
    let Some(evaluators) = (0..count)
        .map(|_| evaluator.worker())
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(frames);
    };
    let (stage, path, times) = (job.stage, job.comp, job.times);
    for (lane, mut worker) in evaluators.into_iter().enumerate() {
        let (tx, rx): (Sender<_>, Lane) = channel();
        let (progress, coming) = (frames.progress.clone(), frames.coming.clone());
        thread::Builder::new()
            .name(format!("bae-export-eval-{lane}"))
            .spawn_scoped(scope, move || {
                for (index, (_, time)) in times.iter().enumerate().skip(lane).step_by(count) {
                    if !progress.reaches(index) {
                        break;
                    }
                    let samples = Arc::new(bae_anim::ImageSamples::new());
                    worker.set_image_samples(Some(samples.clone()));
                    let result = worker.evaluate(stage, path, *time).map(|comp| Prepared {
                        comp,
                        warnings: worker.take_warnings(),
                        samples,
                    });
                    if let Ok(Prepared { comp, .. }) = &result {
                        let ahead = (LAYERS / layers(comp).max(1)).clamp(count, FRAMES);
                        progress.ahead.store(ahead, Ordering::Relaxed);
                        let drawn = *progress.drawn.lock().unwrap();
                        if drawn != usize::MAX {
                            coming.look(index, drawn, comp);
                        }
                    }
                    if tx.send(result).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| RenderError::Other(format!("starting frame worker: {e}")))?;
        frames.lanes.push(rx);
    }
    Ok(frames)
}

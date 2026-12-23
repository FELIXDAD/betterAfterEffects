//! Bound CPU lookahead independently of GPU memory. Each lane owns one
//! evaluator (including its expression caches) and hands its frame to the
//! submitter before starting another. The submitter consumes lanes in order.
use std::sync::{
    Arc,
    mpsc::{Receiver, sync_channel},
};
use std::thread::{self, Scope};

use super::{CompEvaluator, ExportJob, RenderError};

pub(super) struct Prepared {
    pub comp: crate::RenderComp,
    pub warnings: Vec<String>,
    pub samples: Arc<bae_anim::ImageSamples>,
}

type Lane = Receiver<Result<Prepared, RenderError>>;

pub(super) fn workers<'s, 'env>(
    scope: &'s Scope<'s, 'env>,
    evaluator: &dyn CompEvaluator,
    job: &ExportJob<'env>,
    depth: usize,
) -> Result<Vec<Lane>, RenderError> {
    let count = thread::available_parallelism()
        .map_or(1, usize::from)
        .saturating_sub(1)
        .min(depth)
        .min(job.times.len());
    if count < 2 {
        return Ok(Vec::new());
    }
    let Some(evaluators) = (0..count)
        .map(|_| evaluator.worker())
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(Vec::new());
    };
    let (stage, path, times) = (job.stage, job.comp, job.times);
    let mut lanes = Vec::with_capacity(count);
    for (lane, mut worker) in evaluators.into_iter().enumerate() {
        let (tx, rx) = sync_channel(0);
        thread::Builder::new()
            .name(format!("bae-export-eval-{lane}"))
            .spawn_scoped(scope, move || {
                for (_, time) in times.iter().skip(lane).step_by(count) {
                    let samples = Arc::new(bae_anim::ImageSamples::new());
                    worker.set_image_samples(Some(samples.clone()));
                    let result = worker.evaluate(stage, path, *time).map(|comp| Prepared {
                        comp,
                        warnings: worker.take_warnings(),
                        samples,
                    });
                    if tx.send(result).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| RenderError::Other(format!("starting frame worker: {e}")))?;
        lanes.push(rx);
    }
    Ok(lanes)
}

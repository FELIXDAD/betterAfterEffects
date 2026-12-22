//! Desktop receive-side scheduling. The advertised version is always
//! the installed document's, never the version of work in flight.
use super::{ProjectDocs, Route};
use crate::{ConnectionOutcome, DocKey, DocSet, SyncError};
use bae_model::{PreparedImport, StageEvent, loro::VersionVector};
use std::collections::VecDeque;
use std::sync::{Arc, mpsc};

#[derive(Debug)]
struct Batch {
    key: DocKey,
    blobs: Arc<Vec<Vec<u8>>>,
}

#[derive(Debug)]
struct Running {
    batch: Batch,
    result: mpsc::Receiver<Result<PreparedImport, bae_model::ModelError>>,
    release: mpsc::Sender<PreparedImport>,
}

/// One in-flight merge per desktop document. Other documents (including
/// the history) and ordinary interactive updates can still make progress.
#[derive(Default, Debug)]
pub struct BackgroundImports {
    active: Option<Running>,
    queued: VecDeque<Batch>,
}

impl BackgroundImports {
    pub(super) fn defer(
        &mut self,
        key: &DocKey,
        have: &VersionVector,
        batch: &[(VersionVector, Vec<u8>)],
    ) -> bool {
        // A single value can be large. Count missing operations, not bytes.
        let large = batch.iter().any(|(vv, _)| {
            vv.sub_iter(have)
                .map(|s| (s.counter.end - s.counter.start) as u64)
                .sum::<u64>()
                >= 128
        });
        let same = self.active.as_ref().filter(|r| &r.batch.key == key);
        let waiting = self.queued.iter_mut().find(|b| &b.key == key);
        if !large && same.is_none() && waiting.is_none() {
            return false;
        }
        let mut new = Batch {
            key: key.clone(),
            blobs: Arc::default(),
        };
        let pending = waiting.unwrap_or(&mut new);
        for (_, bytes) in batch {
            if !same.is_some_and(|r| r.batch.blobs.contains(bytes))
                && !pending.blobs.contains(bytes)
            {
                Arc::make_mut(&mut pending.blobs).push(bytes.clone());
            }
        }
        if !new.blobs.is_empty() {
            self.queued.push_back(new);
        }
        true
    }

    /// Called once per pump, before the connection makes its version summary.
    pub fn poll(&mut self, docs: &mut ProjectDocs<'_>) -> Result<Option<StageEvent>, SyncError> {
        let Some(job) = &self.active else {
            return Ok(None);
        };
        let result = match job.result.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(None),
            other => other,
        };
        let job = self.active.take().unwrap();
        let batch = job.batch;
        if docs.retired(&batch.key) {
            return Ok(None);
        }
        match docs.route(&batch.key) {
            Route::Stage(id) if docs.stage.sublayer(id).is_some() => {
                if let Ok(merge) = result {
                    let mut prepared = merge?;
                    let installed = docs.stage.install_import(&mut prepared);
                    // Releasing a Loro tree can itself take several frames.
                    let _ = job.release.send(prepared);
                    if let Some(event) = installed? {
                        return Ok(Some(event));
                    }
                    self.queued.push_front(batch);
                    Ok(None)
                } else {
                    // The worker stopped unexpectedly. Keep the original bytes.
                    Ok(Some(docs.stage.import_updates_batch(id, &batch.blobs)?))
                }
            }
            Route::Idle(line, id) => {
                docs.lines_mut().import(&line, id, &batch.blobs)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Start at most one job after reading this pump's incoming messages.
    pub fn start(
        &mut self,
        docs: &mut ProjectDocs<'_>,
        wake: Arc<dyn Fn() + Send + Sync>,
        out: &mut ConnectionOutcome,
    ) {
        if self.active.is_some() {
            return;
        }
        let Some(batch) = self.queued.pop_front() else {
            return;
        };
        if docs.retired(&batch.key) {
            return;
        }
        match docs.route(&batch.key) {
            Route::Stage(id) => {
                let Some(layer) = docs.stage.sublayer(id) else {
                    return;
                };
                if matches!(layer.doc().export_pending_updates(), Ok(None)) {
                    let prepare = layer.prepare_import();
                    let blobs = batch.blobs.clone();
                    let (send, result) = mpsc::channel();
                    let (release, retire) = mpsc::channel();
                    let started = std::thread::Builder::new()
                        .name("bae-sync-import".into())
                        .spawn(move || {
                            let result = prepare(&blobs);
                            if send.send(result).is_ok() {
                                wake();
                                let _ = retire.recv();
                            }
                        });
                    if started.is_ok() {
                        self.active = Some(Running {
                            batch,
                            result,
                            release,
                        });
                        return;
                    }
                }
                match docs.stage.import_updates_batch(id, &batch.blobs) {
                    Ok(event) if !event.is_empty() => out.events.push(event),
                    Ok(_) => {}
                    Err(e) => out.errors.push(e.into()),
                }
            }
            Route::Idle(line, id) => {
                if let Err(e) = docs.lines_mut().import(&line, id, &batch.blobs) {
                    out.errors.push(e);
                }
            }
            _ => {}
        }
    }
}

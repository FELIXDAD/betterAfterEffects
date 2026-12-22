//! Desktop receive-side scheduling. The advertised version is always
//! the installed document's, never the version of work in flight.
use super::{ProjectDocs, Route};
use crate::{ConnectionOutcome, DocKey, DocSet, SyncError};
use bae_model::{PreparedImport, Stage, StageEvent, SublayerId, loro::VersionVector};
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
    result: mpsc::Receiver<Result<Option<PreparedImport>, bae_model::ModelError>>,
    release: mpsc::Sender<PreparedImport>,
}

/// One in-flight merge per desktop document. Other documents (including
/// the history) and ordinary interactive updates can still make progress.
#[derive(Default, Debug)]
pub struct BackgroundImports {
    active: Option<Running>,
    queued: VecDeque<Batch>,
}

impl<'a> ProjectDocs<'a> {
    // Retain the original destination if the user switches branches while
    // a worker is running. Idle stage events stay out of the active UI.
    fn target<'k>(&mut self, key: &'k DocKey) -> Option<(&mut Stage, &'k SublayerId, bool)> {
        match self.route(key) {
            Route::Stage(id) => Some((self.stage, id, true)),
            Route::Idle(line, id) => Some((self.lines_mut().stage_mut(&line)?, id, false)),
            _ => None,
        }
    }

    /// The desktop's ordinary pump, plus a single prepared import handoff.
    /// Publish before the version summary. A racing edit triggers another
    /// merge, and unrelated documents continue through the regular session.
    pub fn pump_background(
        &mut self,
        connection: &mut crate::Connection,
        imports: &'a mut BackgroundImports,
        wake: &Arc<dyn Fn() + Send + Sync>,
    ) -> ConnectionOutcome {
        let completed = imports.poll(self);
        self.imports = Some(imports);
        let mut out = connection.pump(self);
        match completed {
            Ok(Some(event)) if !event.is_empty() => out.events.insert(0, event),
            Ok(_) => {}
            Err(error) => out.errors.push(error),
        }
        let imports = self.imports.take().expect("installed for pump");
        imports.start(self, wake, &mut out);
        out
    }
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
    fn poll(&mut self, docs: &mut ProjectDocs<'_>) -> Result<Option<StageEvent>, SyncError> {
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
            if let Ok(Ok(Some(prepared))) = result {
                let _ = job.release.send(prepared);
            }
            return Ok(None);
        }
        let Some((stage, id, active)) = docs.target(&batch.key) else {
            if let Ok(Ok(Some(prepared))) = result {
                let _ = job.release.send(prepared);
            }
            if let Route::Idle(line, id) = docs.route(&batch.key) {
                docs.lines_mut().import(&line, id, &batch.blobs)?;
            }
            return Ok(None);
        };
        let event = match result {
            Ok(Ok(Some(mut prepared))) => {
                let installed = stage.install_import(&mut prepared);
                // Releasing a Loro tree can itself take several frames.
                let _ = job.release.send(prepared);
                installed
            }
            Ok(Ok(None)) => None,
            Ok(Err(e)) => return Err(e.into()),
            // The worker stopped unexpectedly. Keep the original bytes.
            Err(_) => Some(stage.import_updates_batch(id, &batch.blobs)?),
        };
        if event.is_none() && stage.sublayer(id).is_some() {
            self.queued.push_front(batch);
        }
        Ok(event.filter(|_| active))
    }

    /// Start at most one job after reading this pump's incoming messages.
    fn start(
        &mut self,
        docs: &mut ProjectDocs<'_>,
        wake: &Arc<dyn Fn() + Send + Sync>,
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
        let Some((stage, id, active)) = docs.target(&batch.key) else {
            if let Route::Idle(line, id) = docs.route(&batch.key)
                && let Err(e) = docs.lines_mut().import(&line, id, &batch.blobs)
            {
                out.errors.push(e);
            }
            return;
        };
        let Some(layer) = stage.sublayer(id) else {
            return;
        };
        let prepare = layer.prepare_import();
        let blobs = batch.blobs.clone();
        let (send, result) = mpsc::channel();
        let (release, retire) = mpsc::channel();
        let wake = wake.clone();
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
        } else {
            match stage.import_updates_batch(id, &batch.blobs) {
                Ok(event) if active && !event.is_empty() => out.events.push(event),
                Ok(_) => {}
                Err(e) => out.errors.push(e.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{History, Imported};
    use bae_model::{AuthorId, EventOrigin, Op, PrimPath, PrimType, Specifier, Stage, SublayerId};
    use std::time::{Duration, Instant};

    fn create(stage: &mut Stage, prefix: &str, count: usize) {
        stage
            .transact(&author(), "paste", |tx| {
                for i in 0..count {
                    tx.apply(Op::CreatePrim {
                        path: PrimPath::new(&format!("/{prefix}_{i}")).unwrap(),
                        prim_type: Some(PrimType::LAYER),
                        specifier: Specifier::Def,
                        index: None,
                    })?;
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
    }

    fn author() -> AuthorId {
        AuthorId::new("user:test").unwrap()
    }

    fn updates(stage: &Stage, since: &VersionVector) -> (VersionVector, Vec<u8>) {
        let layer = stage.sublayer(&SublayerId::root()).unwrap();
        (layer.version(), layer.export_updates(since).unwrap())
    }

    fn receive(
        stage: &mut Stage,
        queue: &mut BackgroundImports,
        batch: &[(VersionVector, Vec<u8>)],
    ) -> Imported {
        let mut history = History::new();
        let mut docs = ProjectDocs::new(stage, &mut history);
        docs.imports = Some(queue);
        docs.import_batch(&DocKey::sublayer(&SublayerId::root()), batch)
            .unwrap()
    }

    fn pump(stage: &mut Stage, queue: &mut BackgroundImports) -> Vec<StageEvent> {
        let mut history = History::new();
        let mut docs = ProjectDocs::new(stage, &mut history);
        let mut out = ConnectionOutcome::default();
        if let Some(event) = queue.poll(&mut docs).unwrap() {
            out.events.push(event);
        }
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        queue.start(&mut docs, &wake, &mut out);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        out.events
    }

    fn drain(stage: &mut Stage, queue: &mut BackgroundImports) -> Vec<StageEvent> {
        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(15);
        while queue.active.is_some() || !queue.queued.is_empty() {
            assert!(Instant::now() < deadline);
            events.extend(pump(stage, queue));
            std::thread::sleep(Duration::from_millis(1));
        }
        events
    }

    #[test]
    fn paste_and_undo_are_atomic_even_when_an_edit_wins_the_race() {
        let mut local = Stage::new();
        let mut remote = Stage::new();
        let id = SublayerId::root();
        let peer = local.sublayer(&id).unwrap().doc().peer_id();
        let mut queue = BackgroundImports::default();
        create(&mut remote, "pasted", 200);
        let batch = [updates(&remote, &VersionVector::default())];
        assert!(matches!(
            receive(&mut local, &mut queue, &batch),
            Imported::Done(None)
        ));
        assert!(pump(&mut local, &mut queue).is_empty());
        assert!(queue.active.is_some());
        // Before publication the version summary must not acknowledge the paste.
        assert!(local.sublayer(&id).unwrap().version().is_empty());
        assert!(matches!(
            receive(&mut local, &mut queue, &batch),
            Imported::Done(None)
        ));
        assert!(queue.queued.is_empty());
        create(&mut local, "local", 1);
        let pasted = drain(&mut local, &mut queue);
        assert_eq!(pasted.len(), 1);
        assert_eq!(pasted[0].origin, EventOrigin::Remote);
        assert_eq!(local.sublayer(&id).unwrap().paths().count(), 201);
        assert_eq!(local.sublayer(&id).unwrap().doc().peer_id(), peer);
        remote.undo(&author()).unwrap();
        let undo = [updates(&remote, &batch[0].0)];
        assert!(matches!(
            receive(&mut local, &mut queue, &undo),
            Imported::Done(None)
        ));
        assert_eq!(drain(&mut local, &mut queue).len(), 1);
        assert_eq!(local.sublayer(&id).unwrap().paths().count(), 1);
        assert!(local.prim(&PrimPath::new("/local_0").unwrap()).is_some());
        local.undo(&author()).unwrap();
        assert_eq!(local.sublayer(&id).unwrap().paths().count(), 0);
        assert!(
            local
                .sublayer(&id)
                .unwrap()
                .version()
                .includes_vv(&undo[0].0)
        );
    }

    #[test]
    fn a_followup_cannot_overtake_the_paste_and_pending_ops_are_preserved() {
        let mut remote = Stage::new();
        create(&mut remote, "pasted", 200);
        let paste = [updates(&remote, &VersionVector::default())];
        create(&mut remote, "after", 1);
        let followup = [updates(&remote, &paste[0].0)];
        for reversed in [false, true] {
            let mut local = Stage::new();
            let mut queue = BackgroundImports::default();
            let (first, second) = if reversed {
                (&followup, &paste)
            } else {
                (&paste, &followup)
            };
            receive(&mut local, &mut queue, first);
            assert!(pump(&mut local, &mut queue).is_empty());
            receive(&mut local, &mut queue, second);
            drain(&mut local, &mut queue);
            let layer = local.sublayer(&SublayerId::root()).unwrap();
            assert_eq!(layer.version(), followup[0].0);
            assert_eq!(layer.paths().count(), 201);
        }
    }

    #[test]
    fn ordinary_edits_do_not_wait_for_a_worker() {
        let mut a = Stage::new();
        let mut b = Stage::new();
        create(&mut b, "single", 1);
        let mut queue = BackgroundImports::default();
        let batch = [updates(&b, &VersionVector::default())];
        assert!(matches!(
            receive(&mut a, &mut queue, &batch),
            Imported::Done(Some(_))
        ));
        assert!(queue.active.is_none() && queue.queued.is_empty());
    }
}

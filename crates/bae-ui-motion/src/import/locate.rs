//! File ▸ Replace Footage on a missing item and double-click on its Project row.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use bae_media::SequenceMode;
use bae_model::{AssetFile, PrimPath, UNDO_GROUP, UndoGroup};
use bae_package::{AssetLocator, RelinkPlan};
use bae_ui::{PanelContext, files::ProjectFile, tr};

#[derive(Debug)]
pub(crate) struct Pending {
    result: mpsc::Receiver<Result<Option<RelinkPlan>, String>>,
    cancel: Arc<AtomicBool>,
    revision: u64,
    project: Option<PathBuf>,
    item: PrimPath,
    chosen: PathBuf,
    mode: SequenceMode,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn project(cx: &PanelContext<'_>) -> Option<PathBuf> {
    cx.resources.get::<ProjectFile>().and_then(ProjectFile::get)
}

pub(super) fn start(
    cx: &PanelContext<'_>,
    item: &PrimPath,
    chosen: &Path,
    mode: SequenceMode,
) -> bool {
    let Some(view) = cx.stage.prim(item) else {
        return false;
    };
    let Some(file) = AssetFile::from_prim(&view) else {
        return false;
    };
    let name = file.original.rsplit(['/', '\\']).next().unwrap_or_default();
    let sequence = view.value("kind").and_then(|v| v.as_str()) == Some("sequence");
    // Only the same file (a frame of the same series) relinks. Another one
    // replaces the footage, and where that is missing, the rest that moved
    // along with it is still looked for. (One frame of the series, wanted
    // alone, is another file.)
    let same = if sequence {
        let pattern = view.value("sequence:pattern").and_then(|v| v.as_str());
        mode != SequenceMode::Single && bae_package::resolve::same_series(name, chosen, pattern)
    } else {
        chosen
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    };
    if !same && !crate::footage_status::found(cx.resources).is_missing(item) {
        return false;
    }
    let session = crate::common::session(cx.resources);
    let project_dir = session.lock().footage_project_dir.clone();
    let saved = project(cx);
    let stage = cx.stage.snapshot_reader();
    let (send, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let pending = Pending {
        result,
        cancel: cancel.clone(),
        revision: cx.stage.revision(),
        project: saved.clone(),
        item: item.clone(),
        chosen: chosen.to_owned(),
        mode,
    };
    let item = item.clone();
    let chosen = chosen.to_owned();
    let work = move || -> Result<Option<RelinkPlan>, String> {
        let mappings = saved
            .as_deref()
            .and_then(bae_package::read_manifest)
            .map(|m| m.path_mappings)
            .unwrap_or_default();
        let locator =
            AssetLocator::for_location(saved.as_deref(), mappings).map_err(|e| e.to_string())?;
        if !locator.locate_recorded(&file).is_missing()
            || !locator
                .resolver
                .search_many(std::iter::once((&item, &file)), || {
                    cancel.load(Ordering::Relaxed)
                })
                .is_empty()
        {
            return Ok(None);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let stage = stage().map_err(|e| e.to_string())?;
        let project_dir = project_dir.as_deref();
        let cancelled = || cancel.load(Ordering::Relaxed);
        use bae_package::resolve::{plan_others, plan_relink_nearby};
        let plan = if same {
            plan_relink_nearby(
                &stage,
                &locator,
                &item,
                &chosen,
                true,
                project_dir,
                cancelled,
            )
        } else {
            plan_others(&stage, &locator, &item, &chosen, project_dir, cancelled)
        };
        let mut plan = plan.map_err(|e| e.to_string())?;
        // Another file is read as one: its size, its length, its rate.
        plan.replaced &= !(same && sequence);
        if plan.replaced {
            plan.relinks.retain(|relink| relink.path != item);
        }
        Ok(Some(plan))
    };
    match std::thread::Builder::new()
        .name("bae-locate-footage".into())
        .spawn(move || {
            bae_gpu::warm_up::lower_priority();
            let _ = send.send(work());
            bae_gpu::warm_up::request_redraw();
        }) {
        Ok(_) => session.lock().locating = Some(pending),
        Err(e) => crate::dialogs::alert(cx, tr("Replace Footage File"), e.to_string()),
    }
    true
}

fn replace(cx: &mut PanelContext<'_>, job: &Pending, group: Option<UndoGroup>) {
    super::replace_individual(cx, job.item.clone(), job.chosen.clone(), job.mode, group);
}

pub(crate) fn poll(ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
    let session = crate::common::session(cx.resources);
    let mut state = session.lock();
    let Some(job) = &state.locating else {
        return false;
    };
    if job.project != project(cx) {
        state.locating = None;
        return false;
    }
    let result = match job.result.try_recv() {
        Ok(result) => result,
        Err(mpsc::TryRecvError::Empty) => {
            drop(state);
            let id = egui::Id::new("locate-footage");
            let title = tr("Replace Footage File");
            let text = tr("Finding missing footage…");
            if bae_ui::dialog::busy(ctx, id, title, text, true) {
                session.lock().locating = None;
            }
            ctx.request_repaint_after(Duration::from_millis(80));
            return true;
        }
        Err(error) => Err(error.to_string()),
    };
    let job = state.locating.take().unwrap();
    drop(state);
    match result {
        Ok(None) => replace(cx, &job, None),
        Ok(Some(plan)) => {
            for relink in &plan.relinks {
                super::auto_reload::invalidate(cx.resources, &relink.file.original);
            }
            let others = plan.relinks.len() - usize::from(!plan.replaced);
            let group = plan.replaced.then(UndoGroup::new);
            if !plan.relinks.is_empty() {
                let mut params =
                    serde_json::json!({"assets": plan.relinks, "revision": job.revision});
                if let Some(group) = group {
                    params[UNDO_GROUP] = serde_json::json!(group);
                }
                cx.invoke_with("asset.set_files", params);
            }
            if plan.replaced {
                replace(cx, &job, group);
            }
            // (Another file chosen for the only one there was, or for one of
            // several that have nothing to do with each other.)
            if others != 0 || !plan.replaced && !plan.still_missing.is_empty() {
                crate::dialogs::alert(
                    cx,
                    tr("Replace Footage File"),
                    format!(
                        "{} {}\n{} {}",
                        tr("Additional footage items found:"),
                        others,
                        tr("Still missing:"),
                        plan.still_missing.len()
                    ),
                );
            }
        }
        Err(message) => {
            crate::dialogs::alert(cx, tr("Replace Footage File"), tr(&message).to_owned())
        }
    }
    true
}

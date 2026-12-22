//! Hold the complete selection until the component is available or skipped.
//! A mixed drop still creates a single import command and a single undo step.
use super::{ImportDefaults, Probed, finish_import, probe_selected};
use bae_media::{SequenceMode, component};
use bae_model::{PrimPath, psd::ImportKind};
use bae_ui::{
    PanelContext,
    dialog::{self, Outcome},
    tr,
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug)]
pub(super) struct ImportJob {
    pub(super) paths: Vec<PathBuf>,
    pub(super) defaults: ImportDefaults,
    pub(super) sequence: SequenceMode,
    pub(super) parent: Option<PrimPath>,
    pub(super) comp: Option<PrimPath>,
    pub(super) create_comp: bool,
    pub(super) photoshop_kind: ImportKind,
}

#[derive(Clone, Debug)]
pub struct DecoderDialog {
    job: ImportJob,
    original: Probed,
    installing: Option<Arc<OnceLock<bool>>>,
    failed: bool,
}

impl DecoderDialog {
    pub(super) fn new(job: ImportJob, original: Probed) -> Self {
        Self {
            job,
            original,
            installing: None,
            failed: false,
        }
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    fn download(&mut self, ctx: &egui::Context) {
        let done = Arc::new(OnceLock::new());
        let result = done.clone();
        let ctx = ctx.clone();
        self.failed = false;
        if std::thread::Builder::new()
            .name("bae-decoder-download".into())
            .spawn(move || {
                let ok = match component::install() {
                    Ok(()) => true,
                    Err(error) => {
                        tracing::warn!("Could not install the decoder: {error}");
                        false
                    }
                };
                let _ = result.set(ok);
                ctx.request_repaint();
            })
            .is_ok()
        {
            self.installing = Some(done);
        } else {
            self.failed = true;
        }
    }
    fn retry(&self, cx: &mut PanelContext<'_>) {
        let job = &self.job;
        finish_import(
            cx,
            job,
            probe_selected(&job.paths, &job.defaults, job.sequence),
        );
    }
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        if let Some(&ok) = self.installing.as_ref().and_then(|done| done.get()) {
            if ok {
                self.retry(cx);
                return false;
            }
            self.installing = None;
            self.failed = true;
        }
        let id = egui::Id::new("bae-ui-motion.decoder");
        let busy = self.installing.is_some();
        let shown = dialog::window(ctx, id, tr("Import File"), |ui| {
            ui.set_width(468.);
            ui.label(tr(
                "Some files require the optional FFmpeg decoder component.",
            ));
            if self.failed {
                ui.label(tr(
                    "BAE could not install the decoder. Check the network or install it offline.",
                ));
            }
            if let Some(path) = component::directory() {
                ui.label(tr("For offline installation, place the FFmpeg 8.1 shared libraries in this folder, then retry."));
                let folder = if cfg!(windows) { "bin" } else { "lib" };
                ui.add(
                    egui::Label::new(path.join(folder).display().to_string())
                        .wrap()
                        .selectable(true),
                );
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            if busy {
                ui.label(tr("Downloading the decoder component…"));
            } else {
                ui.label(tr("Download the Windows x64 LGPL shared build from BtbN (82 MB). BAE will retry the import automatically."));
                if dialog::pill(ui, tr("Download decoder component"), true, true).clicked() {
                    self.download(ctx);
                }
            }
            dialog::buttons_labeled(ui, !busy, tr("Retry"), tr("Skip unavailable files"))
        });
        match shown {
            Some(Outcome::Ok) if component::installed() => {
                self.retry(cx);
                false
            }
            Some(Outcome::Ok) => {
                self.failed = true;
                true
            }
            Some(Outcome::Cancel) => {
                finish_import(cx, &self.job, std::mem::take(&mut self.original));
                false
            }
            _ if dialog::closed_by_title_bar(ctx, id) => {
                finish_import(cx, &self.job, std::mem::take(&mut self.original));
                false
            }
            _ => true,
        }
    }
}

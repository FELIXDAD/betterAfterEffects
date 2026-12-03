//! File ▸ Open Project on an After Effects project (`.aep`, #866): read on a
//! worker, since a big project takes seconds; a progress window meanwhile
//! (the UI keeps drawing); then it replaces the open project as an untitled
//! one named after the `.aep` (`view_state::open_ae_project`).

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use bae_interop_ae::ImportReport;
use bae_package::OpenedProject;

use crate::document::Document;
use crate::i18n::tr;

type Read = anyhow::Result<(OpenedProject, ImportReport)>;

/// An After Effects project being read.
pub(super) struct AeOpen {
    pub path: PathBuf,
    rx: mpsc::Receiver<Read>,
}

impl AeOpen {
    /// Starts reading `path`; `wake` runs on the worker when it is done.
    pub fn start(
        path: PathBuf,
        resources: &bae_app::Resources,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let lookup = bae_ui_motion::ae_effect_lookup(resources);
        let (tx, rx) = mpsc::channel();
        let file = path.clone();
        let failed = tx.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-open-aep".into())
            .spawn(move || {
                let _ = tx.send(Document::load_ae(&file, &lookup));
                wake();
            });
        if let Err(error) = spawned {
            let _ = failed.send(Err(error.into()));
        }
        AeOpen { path, rx }
    }

    /// The project once it is read.
    pub fn poll(&self) -> Option<Read> {
        match self.rx.try_recv() {
            Ok(read) => Some(read),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("the project reader stopped")))
            }
        }
    }
}

/// AE's "Open Project" progress window while the project is read.
pub(super) fn progress(ctx: &egui::Context, path: &Path) {
    let id = egui::Id::new("bae.open-ae-project");
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    bae_ui::dialog::window(ctx, id, tr("Open Project"), |ui| {
        ui.set_min_width(320.0);
        ui.label(tr("Opening project..."));
        ui.label(egui::RichText::new(name).color(bae_ui::theme::color::TEXT_DIM));
        ui.add(egui::ProgressBar::new(0.0).animate(true));
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
}

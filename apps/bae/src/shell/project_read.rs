//! File ▸ Open Project, once the unsaved changes were dealt with: the
//! project is read on a worker, since a big one takes seconds, with AE's
//! progress window meanwhile (the UI keeps drawing); then it replaces the
//! open project (`view_state::open_read_project`). After Effects projects
//! (`.aep`, #866) retain their source for Save.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use crate::document::AeRead;
use bae_package::OpenedProject;

use crate::i18n::tr;

type Read = anyhow::Result<(OpenedProject, Option<AeRead>)>;

/// A project being read.
pub(super) struct ProjectRead {
    pub path: PathBuf,
    rx: mpsc::Receiver<Read>,
    /// The project read is a folder that was shared (`collab::was_shared`,
    /// looked at on the worker: the folder may be on a slow NAS, #1056).
    shared: Arc<AtomicBool>,
    /// The file is on a network volume (`collab::on_network_volume`, also
    /// looked at on the worker).
    network: Arc<AtomicBool>,
}

impl ProjectRead {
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
        let shared = Arc::new(AtomicBool::new(false));
        let was_shared = shared.clone();
        let network = Arc::new(AtomicBool::new(false));
        let on_network = network.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-open-project".into())
            .spawn(move || {
                let read = crate::files::read_project(&file, &lookup);
                if crate::collab::on_network_volume(&file) {
                    on_network.store(true, Ordering::Release);
                }
                if let Ok((opened, _)) = &read
                    && opened
                        .project
                        .location()
                        .is_some_and(crate::collab::was_shared)
                {
                    was_shared.store(true, Ordering::Release);
                }
                let _ = tx.send(read);
                wake();
            });
        if let Err(error) = spawned {
            let _ = failed.send(Err(error.into()));
        }
        ProjectRead {
            path,
            rx,
            shared,
            network,
        }
    }

    /// The project read was shared (it opens shared again); known once
    /// [`ProjectRead::poll`] gave it.
    pub fn was_shared(&self) -> bool {
        self.shared.load(Ordering::Acquire)
    }

    /// The file read is on a network volume; known once
    /// [`ProjectRead::poll`] gave it.
    pub fn on_network(&self) -> bool {
        self.network.load(Ordering::Acquire)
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
    let id = egui::Id::new("bae.open-project");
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

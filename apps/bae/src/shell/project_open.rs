//! Desktop project reads own their candidate document. Only the selected job's
//! receiver can publish it, after the outgoing document's discard decision.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use bae_interop_ae::ImportReport;
use bae_package::OpenedProject;

use crate::document::Document;
use crate::files::ReadKind;
use crate::i18n::tr;
use crate::view_state::{self, PreparedView};

pub(super) struct Prepared {
    pub opened: OpenedProject,
    pub report: Option<ImportReport>,
    pub fonts: bae_text::PreparedProjectFonts,
    pub view: PreparedView,
}

impl Prepared {
    pub fn blank_template() -> Self {
        let project = bae_model::Project::new();
        let view = PreparedView::read(&project.stage, None, false, &|_, _, _| Ok(()))
            .expect("infallible observer");
        Self {
            opened: OpenedProject {
                project,
                assets: Default::default(),
            },
            report: None,
            fonts: Default::default(),
            view,
        }
    }
}

#[derive(Clone)]
struct Progress {
    stage: &'static str,
    detail: String,
    count: Option<(u64, u64)>,
}

impl Progress {
    fn label(&self) -> String {
        if self.detail.is_empty() {
            tr(self.stage).to_owned()
        } else {
            format!("{} · {}", tr(self.stage), self.detail)
        }
    }
}

#[derive(Debug)]
pub(super) struct ReadError {
    pub summary: String,
    detail: String,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(fmt, "{}\n{}", self.summary, self.detail)
    }
}

type Read = Result<Prepared, ReadError>;

pub(super) struct ProjectOpen {
    pub path: PathBuf,
    pub kind: ReadKind,
    pub revision: u64,
    pub id: u64,
    pub ready: Option<Prepared>,
    pub started: Instant,
    progress: Arc<Mutex<Progress>>,
    cancelled: Arc<AtomicBool>,
    rx: mpsc::Receiver<Read>,
}

impl Drop for ProjectOpen {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(ready) = self.ready.take().or_else(|| self.rx.try_recv().ok()?.ok()) {
            release(ready);
        }
    }
}

/// Dropping a large Loro document can take longer than a frame.
pub(super) fn release(value: impl Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("bae-release-project".into())
        .spawn(move || drop(value));
}

impl ProjectOpen {
    pub fn start(
        path: PathBuf,
        kind: ReadKind,
        app: &bae_app::App,
        revision: u64,
        wake: impl FnOnce() + Send + 'static,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let started = Instant::now();
        let progress = Arc::new(Mutex::new(Progress {
            stage: "Opening project",
            detail: String::new(),
            count: None,
        }));
        let cancelled = Arc::new(AtomicBool::new(false));
        let lookup = bae_ui_motion::ae_effect_lookup(app.resources());
        let check_fonts = view_state::warn_fonts(app) && kind != ReadKind::Template;
        let (tx, rx) = mpsc::channel();
        let file = path.clone();
        let state = progress.clone();
        let stop = cancelled.clone();
        let failed = tx.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-open-project".into())
            .spawn(move || {
                let log_at = std::cell::Cell::new(started);
                let update = |stage: &'static str, detail: &str, count: Option<(u64, u64)>| {
                    if stop.load(Ordering::Acquire) {
                        return Err(io::Error::other("project open cancelled"));
                    }
                    let mut p = state.lock().unwrap();
                    let finished = count.is_some_and(|(done, total)| total > 0 && done == total && p.count != count);
                    if stage != p.stage || finished || log_at.get().elapsed() >= Duration::from_millis(250) {
                        log_at.set(Instant::now());
                        tracing::debug!(target: "bae_open", ms = started.elapsed().as_millis() as u64, stage, detail, ?count);
                    }
                    p.stage = stage;
                    p.detail.clear();
                    p.detail.push_str(detail);
                    p.count = count;
                    Ok(())
                };
                let result = prepare(&file, kind, &lookup, check_fonts, &update);
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let read = result.map_err(|err| {
                    // Classification can access a slow volume. Release the progress lock first.
                    let step = state.lock().unwrap().label();
                    let summary = crate::file_error::describe_open(&file, &err);
                    ReadError {
                        summary: format!("{}\n{step}\n{summary}", tr("Could not open the project.")),
                        detail: format!("{err:#}"),
                    }
                });
                let _ = tx.send(read);
                wake();
            });
        if let Err(error) = spawned {
            let _ = failed.send(Err(ReadError {
                summary: format!("{} · {}", tr("Opening project"), path.display()),
                detail: error.to_string(),
            }));
        }
        Self {
            path,
            kind,
            revision,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            ready: None,
            started,
            progress,
            cancelled,
            rx,
        }
    }

    pub fn poll(&self) -> Option<Read> {
        if self.ready.is_some() {
            return None;
        }
        match self.rx.try_recv() {
            Ok(read) => Some(read),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(ReadError {
                summary: format!(
                    "{}\n{}",
                    self.path.display(),
                    tr("The project reader stopped.")
                ),
                detail: self.progress.lock().unwrap().label(),
            })),
        }
    }

    pub fn accepts(&self, id: Option<u64>) -> bool {
        id == Some(self.id) && self.ready.is_some()
    }

    /// Returns true if the user cancelled. Draw from a single latest snapshot,
    /// even when the reader completes thousands of items between UI passes.
    pub fn show(&self, ctx: &egui::Context) -> bool {
        if self.ready.is_some() {
            return false;
        }
        let p = self.progress.lock().unwrap().clone();
        p.show_dialog(ctx, &self.path)
    }
}

impl Progress {
    fn show_dialog(&self, ctx: &egui::Context, path: &Path) -> bool {
        let id = egui::Id::new("bae.open-project");
        let cancel = bae_ui::dialog::window(ctx, id, tr("Open Project"), |ui| {
            ui.set_width(360.);
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            ui.label(bae_ui::theme::readable_name(&file).as_ref());
            ui.add(egui::Label::new(tr(self.stage)).truncate());
            // Keep one detail row even between stages so Cancel keeps its position and widget ID.
            let detail = bae_ui::theme::readable_name(&self.detail);
            let text = egui::RichText::new(detail.as_ref()).color(bae_ui::theme::color::TEXT_DIM);
            ui.add(egui::Label::new(text).truncate());
            if let Some((done, total)) = self.count.filter(|(_, total)| *total > 0) {
                ui.add(
                    egui::ProgressBar::new(done as f32 / total as f32)
                        .text(format!("{done} / {total}")),
                );
            } else {
                ui.spinner();
            }
            ui.button(tr("Cancel")).clicked()
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        });
        ctx.request_repaint_after(Duration::from_millis(100));
        cancel == Some(true) || bae_ui::dialog::closed_by_title_bar(ctx, id)
    }
}

fn prepare(
    file: &Path,
    kind: ReadKind,
    lookup: bae_interop_ae::EffectLookup<'_>,
    check_fonts: bool,
    progress: &bae_model::project::LoadObserver<'_>,
) -> anyhow::Result<Prepared> {
    let (opened, report) = if kind == ReadKind::AfterEffects && crate::files::is_ae_project(file) {
        let (opened, report) = Document::load_ae_with_progress(file, lookup, progress)?;
        (opened, Some(report))
    } else {
        (Document::load_with_progress(file, progress)?, None)
    };
    let fonts = bae_text::PreparedProjectFonts::new(opened.font_data_with_progress(progress)?);
    let opened = if kind == ReadKind::Template {
        progress("Resolving template footage", "", None)?;
        Document::template_from(opened)?
    } else {
        opened
    };
    let mut view = PreparedView::read(
        &opened.project.stage,
        opened.project.manifest.extra.get(view_state::MANIFEST_KEY),
        check_fonts,
        progress,
    )?;
    view.prepare_preview(&opened.project.stage, progress)?;
    Ok(Prepared {
        opened,
        report,
        fonts,
        view,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn fixture(dir: &Path, name: &str) -> PathBuf {
        let file = dir.join(name);
        let mut project = bae_model::Project::new();
        let registry = bae_model::CommandRegistry::with_builtins();
        registry
            .execute(
                &mut project.stage,
                &bae_model::AuthorId::system(),
                "prim.create",
                serde_json::json!({"path":"/Shot","prim_type":"Comp"}),
            )
            .unwrap();
        registry
            .execute(
                &mut project.stage,
                &bae_model::AuthorId::system(),
                "attr.set",
                serde_json::json!({"path":"/Shot","attr":"name","value":{"type":"string","value":"镜头（A 02）"}}),
            )
            .unwrap();
        project.save_as(&file).unwrap();
        file
    }

    #[test]
    fn directory_and_package_report_actual_snapshot_bytes_and_items() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Project.bae", "Project.baez"] {
            let file = fixture(dir.path(), name);
            let events = RefCell::new(Vec::new());
            let prepared = prepare(
                &file,
                ReadKind::Project,
                &|_| None,
                true,
                &|stage, detail, count| {
                    events.borrow_mut().push((stage, detail.to_owned(), count));
                    Ok(())
                },
            )
            .unwrap();
            assert!(
                prepared
                    .opened
                    .project
                    .stage
                    .has_prim(&"/Shot".parse().unwrap())
            );
            let events = events.into_inner();
            for step in ["Restoring project items", "Indexing project items"] {
                assert!(events.iter().any(|(s, label, count)| {
                    *s == step && label == "镜头（A 02）" && *count == Some((0, 1))
                }));
            }
            assert!(events.iter().any(|(s, d, c)| *s == "Reading bytes"
                && d.ends_with(".loro")
                && c.is_some_and(|(n, total)| n == total && n > 0)));
            assert!(
                events
                    .iter()
                    .any(|(s, _, c)| *s == "Restoring project items" && *c == Some((1, 1)))
            );
            assert!(
                events
                    .iter()
                    .any(|(s, _, c)| *s == "Indexing project items" && *c == Some((1, 1)))
            );
        }
    }

    #[test]
    fn cancelled_reader_stops_and_stale_ready_result_cannot_be_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path(), "Shot.baez");
        let stopped = prepare(&path, ReadKind::Project, &|_| None, true, &|stage, _, _| {
            if stage == "Reading bytes" {
                Err(io::Error::other("stopped at byte boundary"))
            } else {
                Ok(())
            }
        });
        assert!(format!("{:#}", stopped.err().unwrap()).contains("stopped at byte boundary"));
        let app = bae_app::AppBuilder::new().build();
        let (done, wait) = mpsc::channel();
        let old = ProjectOpen::start(path.clone(), ReadKind::Project, &app, 1, || {});
        let id = old.id;
        drop(old);
        let mut current = ProjectOpen::start(path, ReadKind::Project, &app, 1, move || {
            let _ = done.send(());
        });
        wait.recv_timeout(Duration::from_secs(20)).unwrap();
        current.ready = Some(current.poll().unwrap().unwrap());
        assert!(!current.accepts(Some(id)));
        assert!(current.accepts(Some(current.id)));
    }

    #[test]
    fn replacing_a_ready_read_discards_its_fonts_and_refreshes_the_current_frame() {
        use crate::acceptance::{Gui, find_texts, gui, settle};
        use bae_agent::{FrameRenderer, FrameRequest};
        use bae_text::{FontMatch, FontSystem};
        use bae_ui::Invocation;

        const OLD: &str = "Absent-In-Superseded-Document";
        const EXACT: &str = "BAEFixtureExact-Bold";
        let dir = tempfile::tempdir().unwrap();
        let make_project = |name: &str, font: &str| {
            let mut source = Gui::new();
            source.dispatch(Invocation::with_params(
                "comp.create",
                serde_json::json!({"name": name, "width": 256, "height": 128}),
            ));
            let comp = bae_motion::query::comps(source.stage()).pop().unwrap();
            source.dispatch(Invocation::with_params(
                "text.create",
                serde_json::json!({"comp": comp, "text": "AAA", "font": font, "position": [30, 85]}),
            ));
            let path = dir.path().join(format!("{name}.bae"));
            source.doc.save_as(&path).unwrap();
            path
        };
        let stale = make_project("Old", OLD);
        std::fs::create_dir_all(stale.join("fonts")).unwrap();
        std::fs::write(
            stale.join("fonts/mixed.ttc"),
            include_bytes!("../../../../crates/bae-text/tests/fonts/mixed.ttc"),
        )
        .unwrap();
        let selected = make_project("Current", EXACT);
        let mut ui = gui();
        let ready = |path| {
            let (done, wait) = mpsc::channel();
            let mut job =
                ProjectOpen::start(path, ReadKind::Project, &ui.state().app, 0, move || {
                    done.send(()).unwrap();
                });
            wait.recv_timeout(Duration::from_secs(30)).unwrap();
            job.ready = Some(job.poll().unwrap().unwrap());
            job
        };
        let old = ready(stale);
        let mut current = ready(selected);
        assert!(!current.accepts(Some(old.id)));
        drop(old);
        assert!(current.accepts(Some(current.id)));
        let p = current.ready.take().unwrap();
        let g = ui.state_mut();
        view_state::install_project(
            &mut g.app,
            &mut g.doc,
            &mut g.workspace,
            p.opened,
            None,
            p.view,
            p.fonts,
        );

        let deadline = Instant::now() + Duration::from_secs(45);
        while find_texts(&ui, |label| label.contains(EXACT)).is_empty() {
            assert!(
                Instant::now() < deadline,
                "current document warning missing"
            );
            settle(&mut ui);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(find_texts(&ui, |label| label.contains(OLD)).is_empty());
        let mut fonts = FontSystem::without_system_fonts();
        assert_eq!(fonts.resolve("BAEFixtureLatin-Regular"), FontMatch::Missing);
        assert_eq!(fonts.resolve(EXACT), FontMatch::Missing);

        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let g = ui.state();
        let renderer = crate::agent_render::GpuFrames::for_app(&g.app, g.prefs.clone());
        renderer.set_gpu(gpu);
        let request = FrameRequest {
            comp: g.active_comp().unwrap(),
            frame: 0,
            time: bae_model::Time::ZERO,
            width: 256,
            height: 128,
            frame_count: 1,
        };
        let before = renderer.render(g.stage(), &request).unwrap();
        bae_text::add_project_fonts([include_bytes!(
            "../../../../crates/bae-text/tests/fonts/exact.ttf"
        )
        .to_vec()]);
        let after = renderer.render(g.stage(), &request).unwrap();
        assert!(matches!(fonts.resolve(EXACT), FontMatch::Found(_)));
        assert!(
            before.pixels != after.pixels,
            "frame zero still shows the substitute"
        );
        assert_eq!(
            renderer.render(g.stage(), &request).unwrap().pixels,
            after.pixels
        );
    }

    #[test]
    fn progress_dialog_cancels_by_button_and_escape() {
        use egui_kittest::{Harness, kittest::Queryable as _};

        let progress = Progress {
            stage: "Opening project",
            detail: String::new(),
            count: None,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, (progress, cancelled)| {
                *cancelled |= progress.show_dialog(ui.ctx(), Path::new("Shot.baez"));
            },
            (progress, false),
        );
        bae_ui::theme::install_fonts(&harness.ctx);
        harness.run_steps(3);
        let button = harness.get_by_label(tr("Cancel")).rect();
        harness.hover_at(button.center());
        harness.drag_at(button.center());
        harness.step();
        // The worker publishes a new stage between pointer down and pointer up.
        harness.state_mut().0 = Progress {
            stage: "Reading bytes",
            detail: "Long footage folder name/".repeat(12),
            count: Some((1, 10)),
        };
        harness.run_steps(2);
        let updated_button = harness.get_by_label(tr("Cancel")).rect();
        harness.drop_at(button.center());
        harness.step();
        assert!(harness.state().1, "releasing Cancel must cancel the load");
        assert_eq!(updated_button, button);

        harness.state_mut().1 = false;
        harness.key_press(egui::Key::Escape);
        harness.step();
        assert!(harness.state().1, "Escape must cancel the load");
    }

    #[test]
    fn invalid_project_reports_failed_stage_file_and_cause() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Bad.bae");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("project.json"), b"{").unwrap();
        let app = bae_app::AppBuilder::new().build();
        let (done, wait) = mpsc::channel();
        let job = ProjectOpen::start(path, ReadKind::Project, &app, 0, move || {
            let _ = done.send(());
        });
        wait.recv_timeout(Duration::from_secs(20)).unwrap();
        let error = job.poll().unwrap().err().unwrap().to_string();
        assert!(
            error.contains(tr("Reading project manifest"))
                && error.contains("Bad.bae")
                && error.contains("invalid project.json"),
            "{error}"
        );
    }
}

//! File ▸ Dependencies ▸ Collect Files… (收集文件): AE's dialog — Collect
//! Source Files (All, For All Comps, For Selected Comps, For Queued Comps,
//! None (Project Only)), Generate Report Only, Comments…, the files and size
//! it will collect — then "Collect files into folder": a folder with a copy of
//! the project (`<name>.bae`, its files under `assets/`, through
//! `bae_package::collect_files`) and AE's `<name> Report.txt`. The open
//! project and its files are only read; the unsaved state is collected as it
//! is (AE asks to save first). Scanning and copying run on worker threads;
//! the progress window has Cancel.
//!
//! Beyond AE: Reduce Project (AE's File ▸ Dependencies ▸ Reduce Project, for
//! the collected copy only), Consolidate and Trim (only the times the comps
//! use of each movie and image sequence, with handle frames: Premiere's
//! *Consolidate and Transcode*; `bae_package` video trimming) and one `.baez`
//! package instead of the `.bae` folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_model::{PrimPath, PrimType, Project, ProjectManifest, Stage};
use bae_motion::query;
use bae_package::{
    AssetStatus, PackOptions, PackSource, PackageError, PackageReport, TrimMode, TrimOptions,
    WriteOptions,
};
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::Id;

pub(crate) const ACTION: &str = "motion.file.collect_files";

const TITLE: &str = "Collect Files";
const FAILED: &str = "Collect Files failed.";

/// Collect Source Files: which files go with the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sources {
    All,
    AllComps,
    SelectedComps,
    QueuedComps,
    None,
}

const SOURCES: [(Sources, &str); 5] = [
    (Sources::All, "All"),
    (Sources::AllComps, "For All Comps"),
    (Sources::SelectedComps, "For Selected Comps"),
    (Sources::QueuedComps, "For Queued Comps"),
    (Sources::None, "None (Project Only)"),
];

/// AE 26 zh_CN (`$$$/AE/Dialogs/CollectFiles/…`, `$$$/AE/EGG/LStr/12xx`,
/// `$$$/AE/CollectFile/…`).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Collect Files...", "收集文件..."),
    (TITLE, "收集文件"),
    ("Collect Source Files:", "收集源文件:"),
    ("All", "全部"),
    ("For All Comps", "对于所有合成"),
    ("For Selected Comps", "对于选定合成"),
    ("For Queued Comps", "对于队列合成"),
    ("None (Project Only)", "无（仅项目）"),
    ("Generate Report Only", "仅生成报告"),
    (
        "Reveal collected project in Finder when finished",
        "完成时在 Finder 中显示收集的项目",
    ),
    (
        "Reveal collected project in Explorer when finished",
        "完成时在资源管理器中显示收集的项目",
    ),
    (
        "Reveal generated report in Finder when finished",
        "完成时在 Finder 中显示生成的报告",
    ),
    (
        "Reveal generated report in Explorer when finished",
        "完成时在资源管理器中显示生成的报告",
    ),
    ("Comments...", "注释..."),
    ("Comments", "注释"),
    ("Collect...", "收集..."),
    ("Save...", "保存..."),
    (
        "{n} file(s) ({size}) will be collected.",
        "将收集 {n} 个文件 ({size})。",
    ),
    ("Warning: {n} item(s) are missing.", "警告: 缺少 {n} 项。"),
    ("Determining what to collect...", "正在确定要收集的内容..."),
    ("Collect files into folder", "将文件收集到文件夹中"),
    ("{name} folder", "{name} 文件夹"),
    ("{name} Report.txt", "{name} 报告.txt"),
    (FAILED, "收集文件失败。"),
    (
        "Source files collected: {sources}",
        "收集的源文件: {sources}",
    ),
    ("Number of collected files:  {n}", "收集的文件数: {n}"),
    ("Size of collected files:  {size}", "收集的文件大小: {size}"),
    ("Source files collected to: ", "将源文件收集到: "),
    ("Collected comps:  ", "收集的合成: "),
    ("Number of missing items:  {n}", "缺少的项数: {n}"),
    ("Effects used:  {n}", "使用的效果: {n}"),
    ("Effect:  {name}", "效果: {name}"),
    ("External dependencies:  ", "外部依存关系: "),
    // "None" (无) is the Timeline's.
    ("Comments:  ", "注释: "),
    ("Fonts:  ", "字体: "),
    // Premiere's Project Manager (`$$$/Premiere/DLG/ProjectManagerDialog/…`)
    // for the trimming options.
    ("Consolidate and Trim", "整合并修剪"),
    (
        "Collect only the parts of movies and image sequences the comps use.",
        "只收集合成用到的影片和图像序列片段。",
    ),
    ("Include Handles:", "包含过渡帧:"),
    ("frames", "帧"),
    ("Transcode Exact Frames", "转码（精确到帧）"),
    (
        "Off: whole keyframe groups are copied, without loss.",
        "关闭时按关键帧组原样复制，无损。",
    ),
    ("Save as a Single Package (.baez)", "存为单个包 (.baez)"),
    ("Copying file “{file}”...", "正在复制文件“{file}”..."),
    (
        "Trimmed:  {n}, {from} → {to}",
        "已修剪: {n} 个，{from} → {to}",
    ),
    ("trimmed to {start}–{end} s", "修剪为 {start}–{end} 秒"),
    ("Collected with warnings:", "已收集，但有警告:"),
];

/// Files, bytes and missing items a choice of sources collects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Summary {
    files: u64,
    bytes: u64,
    missing: usize,
}

/// Where the open project is and its name.
#[derive(Clone, Debug)]
struct Source {
    location: Option<PathBuf>,
    name: String,
}

/// The project as it is now, read on a worker.
type StageReader = Box<dyn FnOnce() -> bae_model::Result<Stage> + Send>;

/// A worker's result.
type Pending<T> = Arc<Mutex<Option<mpsc::Receiver<T>>>>;

/// A collection under way: files done, files in all, the file at hand; and
/// Cancel.
#[derive(Debug, Default)]
struct Progress {
    at: Mutex<(usize, usize, String)>,
    stop: AtomicBool,
}

/// What a collection wrote: the folder, `.baez` or report to reveal, and the
/// packer's warnings.
type Collected = (PathBuf, Vec<String>);

/// A collection under way and its result.
type Collecting = (Arc<Progress>, Pending<Result<Collected, String>>);

/// The open Collect Files dialog (its options, then its progress).
#[derive(Clone, Debug)]
pub struct CollectFilesDialog {
    sources: Sources,
    report_only: bool,
    reduce: bool,
    /// Consolidate and Trim, its handle frames and exact-frame re-encoding.
    trim: bool,
    handles: f64,
    reencode: bool,
    single_file: bool,
    reveal: bool,
    comments: String,
    /// The Comments… window's text while it is open.
    editing: Option<String>,
    selected_comps: Vec<PrimPath>,
    queued_comps: Vec<PrimPath>,
    source: Source,
    /// The last scan and the options it was for.
    summary: Option<(PackOptions, Summary)>,
    scanning: Option<(PackOptions, Pending<Result<Summary, String>>)>,
    collecting: Option<Collecting>,
}

impl CollectFilesDialog {
    /// "N file(s) (size) will be collected." once the scan of the chosen
    /// sources is in.
    pub(crate) fn summary_text(&self) -> Option<String> {
        let s = self.current_summary()?;
        Some(
            tr("{n} file(s) ({size}) will be collected.")
                .replace("{n}", &s.files.to_string())
                .replace("{size}", &crate::project::format_bytes(s.bytes)),
        )
    }

    /// The scan of the options as they are now.
    fn current_summary(&self) -> Option<Summary> {
        let options = self.options(self.sources);
        self.summary
            .as_ref()
            .filter(|(o, _)| *o == options)
            .map(|(_, s)| *s)
    }

    fn options(&self, sources: Sources) -> PackOptions {
        let roots = match sources {
            Sources::SelectedComps => self.selected_comps.clone(),
            Sources::QueuedComps => self.queued_comps.clone(),
            _ => Vec::new(),
        };
        PackOptions {
            roots,
            include_unused: sources == Sources::All,
            project_only: sources == Sources::None,
            reduce: self.reduce && reducible(sources),
            trim: (self.trim && sources != Sources::None).then(|| TrimOptions {
                handle_frames: self.handles.clamp(0.0, 100_000.0).round() as u32,
                mode: if self.reencode {
                    TrimMode::Reencode
                } else {
                    TrimMode::PreferPassthrough
                },
                ..TrimOptions::default()
            }),
            ..PackOptions::default()
        }
    }

    /// Whether the choice has anything to collect for (For Selected Comps
    /// with no comp selected has not).
    fn available(&self, sources: Sources) -> bool {
        match sources {
            Sources::SelectedComps => !self.selected_comps.is_empty(),
            Sources::QueuedComps => !self.queued_comps.is_empty(),
            _ => true,
        }
    }

    /// Draws the dialog; `false` when it closed.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        if self.collecting.is_some() {
            return self.progress(ctx, cx);
        }
        self.poll_scan(ctx, cx.stage);
        if let Some(text) = &mut self.editing {
            let id = Id::new("bae-ui-motion.collect-files.comments");
            let shown = dialog::window(ctx, id, tr("Comments"), |ui| {
                ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_width(320.0)
                        .desired_rows(6),
                );
                dialog::buttons(ui, true)
            });
            match shown {
                Some(Outcome::Ok) => self.comments = self.editing.take().unwrap_or_default(),
                Some(Outcome::Cancel) => self.editing = None,
                Some(Outcome::None) => {}
                None => {
                    if dialog::closed_by_title_bar(ctx, id) {
                        self.editing = None;
                    }
                }
            }
            return true;
        }
        let id = Id::new("bae-ui-motion.collect-files");
        let mut comments = false;
        let shown = dialog::window(ctx, id, tr(TITLE), |ui| {
            ui.set_min_width(360.0);
            ui.horizontal(|ui| {
                ui.label(tr("Collect Source Files:"));
                let labels: Vec<&str> = SOURCES.iter().map(|(_, l)| tr(l)).collect();
                let mut i = SOURCES
                    .iter()
                    .position(|(s, _)| *s == self.sources)
                    .unwrap_or(0);
                if bae_ui::widgets::dropdown(ui, id.with("sources"), &mut i, &labels, 180.0)
                    .changed()
                    && self.available(SOURCES[i].0)
                {
                    self.sources = SOURCES[i].0;
                }
            });
            bae_ui::widgets::checkbox(ui, &mut self.report_only, tr("Generate Report Only"));
            let sources = self.sources;
            ui.add_enabled_ui(reducible(sources), |ui| {
                let mut reduce = self.reduce && reducible(sources);
                if bae_ui::widgets::checkbox(ui, &mut reduce, tr("Reduce Project")).changed() {
                    self.reduce = reduce;
                }
            });
            ui.add_enabled_ui(sources != Sources::None, |ui| {
                bae_ui::widgets::checkbox(ui, &mut self.trim, tr("Consolidate and Trim"))
                    .on_hover_text(tr(
                        "Collect only the parts of movies and image sequences the comps use.",
                    ));
                ui.indent(id.with("trim"), |ui| {
                    ui.add_enabled_ui(self.trim, |ui| {
                        ui.horizontal(|ui| {
                            super::fields::number(
                                ui,
                                &mut self.handles,
                                0.0..=100_000.0,
                                0,
                                tr("frames"),
                                tr("Include Handles:"),
                            );
                        });
                        bae_ui::widgets::checkbox(
                            ui,
                            &mut self.reencode,
                            tr("Transcode Exact Frames"),
                        )
                        .on_hover_text(tr("Off: whole keyframe groups are copied, without loss."));
                    });
                });
            });
            ui.add_enabled_ui(!self.report_only && sources != Sources::None, |ui| {
                bae_ui::widgets::checkbox(
                    ui,
                    &mut self.single_file,
                    tr("Save as a Single Package (.baez)"),
                );
            });
            let reveal = match (self.report_only, cfg!(windows)) {
                (false, false) => "Reveal collected project in Finder when finished",
                (false, true) => "Reveal collected project in Explorer when finished",
                (true, false) => "Reveal generated report in Finder when finished",
                (true, true) => "Reveal generated report in Explorer when finished",
            };
            bae_ui::widgets::checkbox(ui, &mut self.reveal, tr(reveal));
            ui.add_space(6.0);
            match self.current_summary() {
                Some(s) => {
                    ui.label(self.summary_text().unwrap_or_default());
                    if s.missing > 0 {
                        ui.label(
                            tr("Warning: {n} item(s) are missing.")
                                .replace("{n}", &s.missing.to_string()),
                        );
                    }
                }
                None => {
                    ui.label(tr("Determining what to collect..."));
                }
            }
            ui.add_space(6.0);
            let ok = if self.report_only {
                "Save..."
            } else {
                "Collect..."
            };
            ui.horizontal(|ui| {
                comments = ui.button(tr("Comments...")).clicked();
                dialog::buttons_labeled(ui, true, tr(ok), tr("Cancel"))
            })
            .inner
        });
        if comments {
            self.editing = Some(self.comments.clone());
        }
        match shown {
            Some(Outcome::Ok) => {
                self.collect(ctx, cx);
                true
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// Starts scanning for the chosen sources, unless done or under way.
    fn poll_scan(&mut self, ctx: &egui::Context, stage: &Stage) {
        if let Some((options, rx)) = &self.scanning {
            let got = rx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|rx| rx.try_recv().ok());
            match got {
                Some(Ok(summary)) => {
                    self.summary = Some((options.clone(), summary));
                    self.scanning = None;
                }
                Some(Err(e)) => {
                    tracing::warn!("collect files scan: {e}");
                    self.summary = Some((
                        options.clone(),
                        Summary {
                            files: 0,
                            bytes: 0,
                            missing: 0,
                        },
                    ));
                    self.scanning = None;
                }
                None => return,
            }
        }
        if self.current_summary().is_some() {
            return;
        }
        let sources = self.sources;
        let (tx, rx) = mpsc::channel();
        let (source, options) = (self.source.clone(), self.options(sources));
        let key = options.clone();
        let read: StageReader = stage.snapshot_reader();
        let ui = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("collect-files-scan".into())
            .spawn(move || {
                let result = (|| {
                    if sources == Sources::None {
                        return Ok(Summary {
                            files: 0,
                            bytes: 0,
                            missing: 0,
                        });
                    }
                    let stage = read().map_err(|e| e.to_string())?;
                    let manifest = source
                        .location
                        .as_deref()
                        .and_then(bae_package::read_manifest);
                    let report = bae_package::scan(
                        &pack_source(&stage, manifest.as_ref(), &source),
                        &options,
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(summary(&report))
                })();
                let _ = tx.send(result);
                ui.request_repaint();
            });
        if spawned.is_ok() {
            self.scanning = Some((key, Arc::new(Mutex::new(Some(rx)))));
        }
    }

    /// Asks where, then collects on a worker.
    fn collect(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) {
        let request = bae_ui::files::SaveRequest {
            title: tr("Collect files into folder").to_owned(),
            filters: Vec::new(),
            directory: self
                .source
                .location
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned),
            file_name: tr("{name} folder").replace("{name}", &self.source.name),
        };
        let Some(folder) = bae_ui::files::SharedFilePicker::save(cx.resources, &request) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(Progress::default());
        let job = Job {
            sources: self.sources,
            report_only: self.report_only,
            single_file: self.single_file && !self.report_only,
            options: self.options(self.sources),
            comments: self.comments.clone(),
            folder,
            progress: progress.clone(),
        };
        let source = self.source.clone();
        let read: StageReader = cx.stage.snapshot_reader();
        let ui = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("collect-files".into())
            .spawn(move || {
                let result = read()
                    .map_err(|e| e.to_string())
                    .and_then(|stage| job.run(&stage, &source));
                let _ = tx.send(result);
                ui.request_repaint();
            });
        if spawned.is_ok() {
            self.collecting = Some((progress, Arc::new(Mutex::new(Some(rx)))));
        }
    }

    fn progress(&self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let Some((progress, rx)) = &self.collecting else {
            return false;
        };
        let got = rx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|rx| rx.try_recv());
        match got {
            Some(Ok(Ok((written, warnings)))) => {
                if self.reveal {
                    bae_platform::reveal(&written);
                }
                if !warnings.is_empty() {
                    let mut message = tr("Collected with warnings:").to_owned();
                    for w in warnings {
                        message.push_str("\n• ");
                        message.push_str(&w);
                    }
                    super::alert(cx, tr(TITLE), message);
                }
                return false;
            }
            // Cancelled: the worker removed what it wrote.
            Some(Ok(Err(_))) if progress.stop.load(Ordering::Acquire) => return false,
            Some(Ok(Err(message))) => {
                super::alert(cx, tr(TITLE), format!("{}\n\n{message}", tr(FAILED)));
                return false;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) | None => return false,
            Some(Err(mpsc::TryRecvError::Empty)) => {}
        }
        let (done, total, file) = progress
            .at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let id = Id::new("bae-ui-motion.collect-files.progress");
        let shown = dialog::window(ctx, id, tr(TITLE), |ui| {
            ui.set_min_width(360.0);
            if file.is_empty() {
                ui.label(tr("Determining what to collect..."));
            } else {
                ui.label(tr("Copying file “{file}”...").replace("{file}", &file));
            }
            ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32));
            ui.add_space(4.0);
            let stopping = progress.stop.load(Ordering::Acquire);
            ui.add_enabled_ui(!stopping, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 24.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| ui.button(tr("Cancel")).clicked(),
                )
                .inner
            })
            .inner
        });
        if shown == Some(true) || dialog::closed_by_title_bar(ctx, id) {
            progress.stop.store(true, Ordering::Release);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        true
    }
}

fn pack_source<'a>(
    stage: &'a Stage,
    manifest: Option<&'a ProjectManifest>,
    source: &'a Source,
) -> PackSource<'a> {
    PackSource {
        manifest,
        ..PackSource::stage(stage, source.location.as_deref())
    }
}

/// AE offers Reduce Project for the comp choices.
fn reducible(sources: Sources) -> bool {
    matches!(
        sources,
        Sources::AllComps | Sources::SelectedComps | Sources::QueuedComps
    )
}

fn summary(report: &PackageReport) -> Summary {
    Summary {
        files: report.stats.files,
        bytes: report.stats.asset_bytes,
        missing: report.stats.missing,
    }
}

/// One Collect Files run.
struct Job {
    sources: Sources,
    report_only: bool,
    /// `<name>.baez` instead of the `<name>.bae` folder.
    single_file: bool,
    options: PackOptions,
    comments: String,
    folder: PathBuf,
    progress: Arc<Progress>,
}

impl Job {
    /// Writes the collected project (unless Generate Report Only) and the
    /// report into the folder; what to reveal when done and the warnings.
    fn run(&self, stage: &Stage, source: &Source) -> Result<Collected, String> {
        let err = |e: &dyn std::fmt::Display| e.to_string();
        std::fs::create_dir_all(&self.folder).map_err(|e| err(&e))?;
        let manifest = source
            .location
            .as_deref()
            .and_then(bae_package::read_manifest);
        let at = &self.progress.at;
        let report_progress = |done: usize, total: usize, file: &str| {
            let name = file.rsplit('/').next().unwrap_or(file).to_owned();
            *at.lock().unwrap_or_else(|e| e.into_inner()) = (done, total, name);
        };
        let from = pack_source(stage, manifest.as_ref(), source)
            .with_progress(&report_progress, &self.progress.stop);
        let ext = if self.single_file { "baez" } else { "bae" };
        let project_dir = self.folder.join(format!("{}.{ext}", source.name));
        let report = match (self.report_only, self.sources) {
            (true, Sources::None) => None,
            (true, _) => Some(bae_package::scan(&from, &self.options).map_err(|e| err(&e))?),
            (false, Sources::None) => {
                // The project alone: its files stay where they are.
                let mut project = Project::from_stage(copy(stage)?);
                if let Some(m) = manifest {
                    project.manifest = m;
                }
                if project_dir.exists() {
                    return Err(format!("{} exists", project_dir.display()));
                }
                project.save_as(&project_dir).map_err(|e| err(&e))?;
                None
            }
            (false, _) if self.single_file => Some(
                bae_package::pack(&from, &project_dir, &self.options, WriteOptions::default())
                    .map_err(|e| cancelled_or(&e))?,
            ),
            (false, _) => Some(
                bae_package::collect_files(&from, &project_dir, &self.options)
                    .map_err(|e| cancelled_or(&e))?,
            ),
        };
        let text = report_text(stage, self, report.as_ref(), &project_dir);
        let file = self
            .folder
            .join(tr("{name} Report.txt").replace("{name}", &source.name));
        std::fs::write(&file, text).map_err(|e| err(&e))?;
        let warnings = report.map_or(Vec::new(), |r| {
            r.warnings.iter().map(|w| w.message.clone()).collect()
        });
        Ok((if self.report_only { file } else { project_dir }, warnings))
    }
}

/// The error text; empty for Cancel (nothing to tell).
fn cancelled_or(e: &PackageError) -> String {
    match e {
        PackageError::Cancelled => String::new(),
        other => other.to_string(),
    }
}

/// An independent copy of `stage` (the same sublayers).
fn copy(stage: &Stage) -> Result<Stage, String> {
    stage.snapshot_reader()().map_err(|e| e.to_string())
}

/// The comps a collection covers: the roots and the comps nested in them
/// (every comp for the whole project).
fn comps_in_scope(stage: &Stage, roots: &[PrimPath]) -> Vec<PrimPath> {
    if roots.is_empty() {
        return query::comps(stage);
    }
    let mut out: Vec<PrimPath> = Vec::new();
    let mut todo: Vec<PrimPath> = roots.to_vec();
    while let Some(comp) = todo.pop() {
        if out.contains(&comp) {
            continue;
        }
        for layer in query::comp_layers(stage, &comp) {
            if let Some(src) = stage
                .prim(&layer)
                .and_then(|v| {
                    v.value("source")
                        .and_then(bae_model::Value::as_prim_ref)
                        .cloned()
                })
                .filter(|s| query::comp_info(stage, s).is_some())
            {
                todo.push(src);
            }
        }
        out.push(comp);
    }
    out
}

/// AE's `<name> Report.txt`.
fn report_text(
    stage: &Stage,
    job: &Job,
    report: Option<&PackageReport>,
    project_dir: &Path,
) -> String {
    let n = |key: &str, v: &dyn std::fmt::Display| tr(key).replace("{n}", &v.to_string());
    let mut lines: Vec<String> = Vec::new();
    let label = SOURCES
        .iter()
        .find(|(s, _)| *s == job.sources)
        .map_or("", |(_, l)| tr(l));
    lines.push(tr("Source files collected: {sources}").replace("{sources}", label));
    lines.push(String::new());
    let (files, bytes) = report.map_or((0, 0), |r| (r.stats.files, r.stats.asset_bytes));
    lines.push(n("Number of collected files:  {n}", &files));
    lines.push(
        tr("Size of collected files:  {size}")
            .replace("{size}", &crate::project::format_bytes(bytes)),
    );
    if let Some(stats) = report.map(|r| &r.stats).filter(|s| s.trimmed > 0) {
        lines.push(
            tr("Trimmed:  {n}, {from} → {to}")
                .replace("{n}", &stats.trimmed.to_string())
                .replace(
                    "{from}",
                    &crate::project::format_bytes(stats.untrimmed_bytes),
                )
                .replace("{to}", &crate::project::format_bytes(stats.asset_bytes)),
        );
    }
    if !job.report_only {
        lines.push(format!(
            "{}{}",
            tr("Source files collected to: "),
            project_dir.display()
        ));
    }
    if let Some(report) = report {
        for a in report
            .assets
            .iter()
            .filter(|a| a.status == AssetStatus::Packed)
        {
            if let Some(src) = &a.source {
                match &a.trim {
                    Some(t) => lines.push(format!(
                        "    {src}  ({})",
                        tr("trimmed to {start}–{end} s")
                            .replace("{start}", &format!("{:.3}", t.start.as_seconds()))
                            .replace("{end}", &format!("{:.3}", t.end.as_seconds()))
                    )),
                    None => lines.push(format!("    {src}")),
                }
            }
        }
    }
    let comps = comps_in_scope(stage, &job.options.roots);
    lines.push(String::new());
    lines.push(tr("Collected comps:  ").to_owned());
    for c in &comps {
        lines.push(format!("    {}", query::display_name_of(stage, c)));
    }
    if let Some(report) = report {
        let missing: Vec<_> = report.missing().collect();
        lines.push(String::new());
        lines.push(n("Number of missing items:  {n}", &missing.len()));
        for a in missing {
            let name = a.name.clone().unwrap_or_else(|| a.path.to_string());
            lines.push(format!(
                "    {name}  {}",
                a.original.as_deref().unwrap_or("")
            ));
        }
    }
    // The effects of the layers in those comps, each once.
    let mut effects: Vec<String> = Vec::new();
    for comp in &comps {
        for layer in query::comp_layers(stage, comp) {
            for fx in bae_motion::effect::effects_of(stage, &layer) {
                if stage.prim(&fx).is_some_and(|v| v.is_a(&PrimType::EFFECT)) {
                    let name = query::display_name_of(stage, &fx);
                    if !effects.contains(&name) {
                        effects.push(name);
                    }
                }
            }
        }
    }
    effects.sort();
    lines.push(String::new());
    lines.push(n("Effects used:  {n}", &effects.len()));
    for e in &effects {
        lines.push(format!(
            "    {}",
            tr("Effect:  {name}").replace("{name}", e)
        ));
    }
    lines.push(String::new());
    lines.push(tr("External dependencies:  ").to_owned());
    let fonts: Vec<&str> = report.map_or(Vec::new(), |r| {
        r.fonts.iter().map(|f| f.name.as_str()).collect()
    });
    if fonts.is_empty() {
        lines.push(format!("    {}", tr("None")));
    } else {
        lines.push(format!("    {}{}", tr("Fonts:  "), fonts.join(", ")));
    }
    lines.push(String::new());
    lines.push(tr("Comments:  ").to_owned());
    lines.extend(job.comments.lines().map(|l| format!("    {l}")));
    lines.push(String::new());
    lines.join("\n")
}

/// Opens the dialog for the open project.
pub(crate) fn open(cx: &PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let selected_comps: Vec<PrimPath> = session
        .lock()
        .selected_items
        .iter()
        .filter(|i| query::comp_info(cx.stage, i).is_some())
        .cloned()
        .collect();
    let mut queued_comps: Vec<PrimPath> = Vec::new();
    for item in crate::render_queue::shared(cx.resources).lock().items() {
        if item.render && !queued_comps.contains(&item.comp) {
            queued_comps.push(item.comp.clone());
        }
    }
    let location = cx
        .resources
        .get::<bae_ui::files::ProjectFile>()
        .and_then(|f| f.get());
    let name = location.as_deref().and_then(Path::file_stem).map_or_else(
        || tr("Untitled Project").to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let dialogs = super::shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(super::Dialog::CollectFiles(Box::new(CollectFilesDialog {
            sources: Sources::All,
            report_only: false,
            reduce: false,
            trim: false,
            handles: 30.0,
            reencode: false,
            single_file: false,
            reveal: false,
            comments: String::new(),
            editing: None,
            selected_comps,
            queued_comps,
            source: Source { location, name },
            summary: None,
            scanning: None,
            collecting: None,
        })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Collects a project with a footage file into `<name>.bae` (the file
    /// under `assets/`) and writes the report next to it.
    #[test]
    fn collects_the_project_and_writes_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.png");
        std::fs::write(&clip, b"not really a png").unwrap();
        let mut stage = Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, p: serde_json::Value| {
            reg.execute(stage, &author, id, p).unwrap().output
        };
        let comp = run(&mut stage, "comp.create", serde_json::json!({}))["path"]
            .as_str()
            .unwrap()
            .to_owned();
        let asset = run(
            &mut stage,
            "item.import",
            serde_json::json!({"files": [{"path": clip, "name": "clip.png"}]}),
        )["items"][0]
            .as_str()
            .unwrap()
            .to_owned();
        run(
            &mut stage,
            "layer.create",
            serde_json::json!({"comp": comp, "kind": "footage", "source": asset}),
        );
        let source = Source {
            location: None,
            name: "Shot".into(),
        };
        let out = dir.path().join("Shot folder");
        let job = Job {
            sources: Sources::All,
            report_only: false,
            single_file: false,
            options: PackOptions::default(),
            comments: "for the grade".into(),
            folder: out.clone(),
            progress: Arc::default(),
        };
        let (written, _) = job.run(&stage, &source).unwrap();
        assert_eq!(written, out.join("Shot.bae"));
        assert!(written.join("project.json").is_file());
        let copied: Vec<_> = walk(&written.join("assets"));
        assert_eq!(copied.len(), 1, "{copied:?}");
        let report = std::fs::read_to_string(out.join("Shot Report.txt")).unwrap();
        assert!(report.contains("Number of collected files:  1"), "{report}");
        assert!(report.contains("for the grade"), "{report}");
        // Generate Report Only: the report, no project.
        let only = dir.path().join("Report only");
        let job = Job {
            report_only: true,
            folder: only.clone(),
            ..job
        };
        assert_eq!(
            job.run(&stage, &source).unwrap().0,
            only.join("Shot Report.txt")
        );
        assert!(!only.join("Shot.bae").exists());
        // One .baez instead of the folder.
        let single = dir.path().join("Single");
        let job = Job {
            report_only: false,
            single_file: true,
            folder: single.clone(),
            ..job
        };
        let (written, _) = job.run(&stage, &source).unwrap();
        assert_eq!(written, single.join("Shot.baez"));
        assert!(written.is_file());
    }

    /// The choices map to the packing options: Reduce Project only for the
    /// comp choices, trimming with its handle frames.
    #[test]
    fn choices_map_to_pack_options() {
        let comp = PrimPath::new("/comps/A").unwrap();
        let mut d = CollectFilesDialog {
            sources: Sources::All,
            report_only: false,
            reduce: true,
            trim: true,
            handles: 12.0,
            reencode: true,
            single_file: false,
            reveal: false,
            comments: String::new(),
            editing: None,
            selected_comps: vec![comp.clone()],
            queued_comps: Vec::new(),
            source: Source {
                location: None,
                name: "Shot".into(),
            },
            summary: None,
            scanning: None,
            collecting: None,
        };
        let all = d.options(Sources::All);
        assert!(all.include_unused && !all.reduce && !all.project_only);
        let trim = all.trim.unwrap();
        assert_eq!((trim.handle_frames, trim.mode), (12, TrimMode::Reencode));
        let selected = d.options(Sources::SelectedComps);
        assert!(selected.reduce && !selected.include_unused);
        assert_eq!(selected.roots, [comp]);
        let none = d.options(Sources::None);
        assert!(none.project_only && none.trim.is_none() && !none.reduce);
        d.trim = false;
        assert!(d.options(Sources::AllComps).trim.is_none());
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }
}

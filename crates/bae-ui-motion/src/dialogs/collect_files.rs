//! File ▸ Dependencies ▸ Collect Files… (收集文件): AE's dialog — Collect
//! Source Files (All, For All Comps, For Selected Comps, For Queued Comps,
//! None (Project Only)), Generate Report Only, Comments…, the files and size
//! it will collect — then "Collect files into folder": a folder with a copy of
//! the project (`<name>.bae`, its files under `assets/`, through
//! `bae_package::collect_files`) and AE's `<name> Report.txt`. The open
//! project and its files are only read; the unsaved state is collected as it
//! is (AE asks to save first). Scanning and copying run on worker threads;
//! the progress window has Cancel. Reduce Project keeps only the comps
//! collected for (and what they use) in the collected copy.
//!
//! What AE's dialog does not have (trimming footage, one `.baez`, fonts) is in
//! File ▸ Dependencies ▸ Package Project… (`package_project`).

use bae_model::ColdSort as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_model::{PrimPath, PrimType, ProjectManifest, Stage};
use bae_motion::query;
use bae_package::{AssetStatus, PackOptions, PackSource, PackageError, PackageReport};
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
    // $$$/AE/CollectFiles/CopyingFile
    (
        "Copying file “{file}” ({n})...",
        "正在复制文件“{file}”({n})...",
    ),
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
    /// The pixels of its photo documents.
    blocks: Option<bae_blocks::Blocks>,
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

/// What a collection wrote: the folder or report to reveal, and the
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
    reveal: bool,
    comments: String,
    /// The Comments… window's text while it is open.
    editing: Option<String>,
    selected_comps: Vec<PrimPath>,
    queued_comps: Vec<PrimPath>,
    source: Source,
    summary: Option<(Sources, Summary)>,
    scanning: Option<(Sources, Pending<Result<Summary, String>>)>,
    collecting: Option<Collecting>,
}

impl CollectFilesDialog {
    /// "N file(s) (size) will be collected." once the scan of the chosen
    /// sources is in.
    pub(crate) fn summary_text(&self) -> Option<String> {
        let (_, s) = self.summary.filter(|(s, _)| *s == self.sources)?;
        Some(
            tr("{n} file(s) ({size}) will be collected.")
                .replace("{n}", &s.files.to_string())
                .replace("{size}", &crate::project::format_bytes(s.bytes)),
        )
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
            reduce: self.reduce && reducible(sources),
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
            let reveal = match (self.report_only, cfg!(windows)) {
                (false, false) => "Reveal collected project in Finder when finished",
                (false, true) => "Reveal collected project in Explorer when finished",
                (true, false) => "Reveal generated report in Finder when finished",
                (true, true) => "Reveal generated report in Explorer when finished",
            };
            bae_ui::widgets::checkbox(ui, &mut self.reveal, tr(reveal));
            ui.add_space(6.0);
            match self.summary.filter(|(s, _)| *s == self.sources) {
                Some((_, s)) => {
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
            if !self.report_only {
                super::no_history_note(ui);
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
        if let Some((sources, rx)) = &self.scanning {
            let got = rx
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|rx| rx.try_recv().ok());
            match got {
                Some(Ok(summary)) => {
                    self.summary = Some((*sources, summary));
                    self.scanning = None;
                }
                Some(Err(e)) => {
                    tracing::warn!("collect files scan: {e}");
                    self.summary = Some((
                        *sources,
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
        if self.summary.is_some_and(|(s, _)| s == self.sources) {
            return;
        }
        let sources = self.sources;
        let (tx, rx) = mpsc::channel();
        let (source, options) = (self.source.clone(), self.options(sources));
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
            self.scanning = Some((sources, Arc::new(Mutex::new(Some(rx)))));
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
        let got = rx.lock().unwrap().as_ref().map(|rx| rx.try_recv());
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
        let (done, total, file) = progress.at.lock().unwrap().clone();
        let id = Id::new("bae-ui-motion.collect-files.progress");
        let shown = dialog::window(ctx, id, tr(TITLE), |ui| {
            ui.set_min_width(360.0);
            if file.is_empty() {
                ui.label(tr("Determining what to collect..."));
            } else {
                ui.label(
                    tr("Copying file “{file}” ({n})...")
                        .replace("{file}", &file)
                        .replace("{n}", &format!("{}/{total}", done + 1)),
                );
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
        ..PackSource::stage(stage, source.location.as_deref()).with_blocks(source.blocks.as_ref())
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
            *at.lock().unwrap() = (done, total, name);
        };
        let from = pack_source(stage, manifest.as_ref(), source)
            .with_progress(&report_progress, &self.progress.stop);
        let project_file = self.folder.join(format!("{}.bae", source.name));
        let report = match (self.report_only, self.sources) {
            (true, Sources::None) => None,
            (true, _) => Some(bae_package::scan(&from, &self.options).map_err(|e| err(&e))?),
            (false, Sources::None) => {
                // The project alone: its files stay where they are.
                let alone = PackOptions {
                    project_only: true,
                    ..self.options.clone()
                };
                bae_package::collect_files(&from, &project_file, &alone)
                    .map_err(|e| cancelled_or(&e))?;
                None
            }
            (false, _) => Some(
                bae_package::collect_files(&from, &project_file, &self.options)
                    .map_err(|e| cancelled_or(&e))?,
            ),
        };
        let text = report_text(stage, self, report.as_ref(), &project_file);
        let file = self
            .folder
            .join(tr("{name} Report.txt").replace("{name}", &source.name));
        std::fs::write(&file, text).map_err(|e| err(&e))?;
        let warnings = report.map_or(Vec::new(), |r| super::package_project::warnings(&r));
        Ok((if self.report_only { file } else { project_file }, warnings))
    }
}

/// The error text; empty for Cancel (nothing to tell).
fn cancelled_or(e: &PackageError) -> String {
    match e {
        PackageError::Cancelled => String::new(),
        other => other.to_string(),
    }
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
    project_file: &Path,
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
    if !job.report_only {
        lines.push(format!(
            "{}{}",
            tr("Source files collected to: "),
            project_file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        ));
    }
    if let Some(report) = report {
        for a in report
            .assets
            .iter()
            .filter(|a| a.status == AssetStatus::Packed)
        {
            // Names only: the report goes along with the project.
            if let Some(src) = &a.source {
                lines.push(format!("    {}", bae_model::asset::name_of(src)));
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
                a.original.as_deref().map_or("", bae_model::asset::name_of)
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
    effects.cold_sort();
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
    let file = cx.resources.get::<bae_ui::files::ProjectFile>();
    let location = file.and_then(|f| f.get());
    let named = file.and_then(|f| f.named());
    let name = named.as_deref().and_then(Path::file_stem).map_or_else(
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
            reveal: false,
            comments: String::new(),
            editing: None,
            selected_comps,
            queued_comps,
            source: Source {
                location,
                name,
                blocks: (cx.resources.get::<bae_blocks::OpenBlocks>()).and_then(|open| open.get()),
            },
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
            blocks: None,
        };
        let out = dir.path().join("Shot folder");
        let job = Job {
            sources: Sources::All,
            report_only: false,
            options: PackOptions::default(),
            comments: "for the grade".into(),
            folder: out.clone(),
            progress: Arc::default(),
        };
        let (written, _) = job.run(&stage, &source).unwrap();
        assert_eq!(written, out.join("Shot.bae"));
        assert!(written.is_file());
        let copied: Vec<_> = walk(&out.join("assets"));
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

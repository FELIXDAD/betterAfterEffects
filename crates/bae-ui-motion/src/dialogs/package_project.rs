//! File ▸ Dependencies ▸ Package Project… (打包项目…), BAE's own: the project
//! and the files it uses in one `.baez` (or a `.bae` folder), with what AE's
//! Collect Files does not offer — Consolidate and Trim (only the times the
//! comps use of each movie and image sequence, plus handle frames:
//! Premiere's *Consolidate and Transcode*; `bae_package` video trimming) and
//! Collect Fonts (the font files whose license allows it, into `fonts/`; the
//! package's fonts are used when it is opened). Missing fonts are reported as
//! AE does.
//!
//! A worker thread with a copy of the project counts what will be packaged
//! as the options change, then packages it behind a progress window with
//! Cancel. The open project and its files are only read.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_model::PrimPath;
use bae_motion::query;
use bae_package::{
    FontPolicy, FontStatus, PackOptions, PackSource, PackageError, PackageReport, TrimMode,
    TrimOptions, WarningCode, WriteOptions,
};
use bae_ui::dialog::{self, Outcome};
use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use egui::Id;

pub(crate) const ACTION: &str = "motion.file.package_project";

const TITLE: &str = "Package Project";
const FAILED: &str = "Package Project failed.";
const DETERMINING: &str = "Determining what to package...";
const FONTS_NOTE: &str =
    "Font files whose license allows it; the operating system's fonts are not collected.";
const REENCODE_NOTE: &str = "Re-encodes the picture at a high bit rate to keep exactly the used frames. Off: whole keyframe groups are copied without loss.";

/// Which files go with the project (Collect Files' choices, without None).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sources {
    All,
    AllComps,
    SelectedComps,
    QueuedComps,
}

/// The labels are Collect Files' (`collect_files::ZH`).
const SOURCES: [(Sources, &str); 4] = [
    (Sources::All, "All"),
    (Sources::AllComps, "For All Comps"),
    (Sources::SelectedComps, "For Selected Comps"),
    (Sources::QueuedComps, "For Queued Comps"),
];

const NOT_FOUND: &str = "Footage not found and not included:";
const OTHER_PROJECTS: &str = "Other projects it refers to, not included:";
const NOT_TRIMMED: &str = "Movies that cannot be trimmed, included whole:";
const TRIM_FAILED: &str = "Movies whose trimming failed, included whole:";
const NOT_SMALLER: &str = "Movies that trimming does not make smaller, included whole:";
const NO_PIXELS: &str =
    "Layers with pixels that could not be found; they are missing in the package:";
const NO_ORIGINALS: &str = "Original files of documents that could not be found; saved in their \
                            own format again the documents lose what only these have:";
/// Missing files the warnings name before the rest is only counted.
const NAMED: usize = 10;

const FORMATS: [&str; 2] = ["Single Package (.baez)", "Folder with Project and Footage"];

/// The trimming options in Premiere's Project Manager words
/// (`$$$/Premiere/DLG/ProjectManagerDialog/…`).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Package Project...", "打包项目..."),
    (TITLE, "打包项目"),
    ("Consolidate and Trim", "整合并修剪"),
    (
        "Package only the parts of movies and image sequences the comps use.",
        "只打包合成用到的影片和图像序列片段。",
    ),
    ("Include Handles:", "包含过渡帧:"),
    ("frames", "帧"),
    ("Transcode Exact Frames", "转码（精确到帧）"),
    (
        REENCODE_NOTE,
        "以高码率重新编码画面，只保留用到的帧。关闭时按关键帧组原样复制，无损。",
    ),
    ("Save As:", "存储为:"),
    ("Single Package (.baez)", "单个包 (.baez)"),
    ("Folder with Project and Footage", "文件夹（项目和素材）"),
    ("BAE Package", "BAE 包"),
    (
        "{n} file(s) ({size}) will be packaged.",
        "将打包 {n} 个文件 ({size})。",
    ),
    (
        "{n} file(s) (about {size}) will be packaged.",
        "将打包 {n} 个文件（约 {size}）。",
    ),
    (
        super::NO_HISTORY,
        "不包含编辑历史，也不包含这台电脑上的文件夹路径。",
    ),
    (DETERMINING, "正在计算要打包的文件和大小..."),
    ("Package...", "打包..."),
    ("Packaging “{file}” ({n})...", "正在打包“{file}”({n})..."),
    ("Reveal in Finder when finished", "完成时在 Finder 中显示"),
    (
        "Reveal in Explorer when finished",
        "完成时在资源管理器中显示",
    ),
    ("Packaged with warnings:", "已打包，但有警告:"),
    (NOT_FOUND, "找不到、没有放进去的素材:"),
    (" and {n} more", " 等，另有 {n} 个"),
    (OTHER_PROJECTS, "引用的其他项目，没有放进去:"),
    (NOT_TRIMMED, "这些影片不能修剪，放进去的是整个文件:"),
    (TRIM_FAILED, "这些影片修剪失败，放进去的是整个文件:"),
    (NOT_SMALLER, "这些影片修剪后不会变小，放进去的是整个文件:"),
    (NO_PIXELS, "这些图层有像素找不到，包里缺这几处:"),
    (
        NO_ORIGINALS,
        "有的文档找不到打开时的原文件，以后存回 .ai、.psd 时会少掉只有原文件里才有的东西:",
    ),
    (FAILED, "打包项目失败。"),
    ("Collect Fonts", "收集字体"),
    (
        FONTS_NOTE,
        "只收集许可允许嵌入的字体文件；操作系统自带的字体不收集。",
    ),
    // AE's missing-fonts alert.
    ("Project has missing fonts.", "项目具有缺失字体。"),
    (
        "Fonts not packaged (their license does not allow it, or fonts of the system):",
        "未打包的字体（许可不允许嵌入，或是系统字体）:",
    ),
    (
        "Fonts recorded by name only; the receiver needs them installed:",
        "只记录了字体名称，对方需要安装这些字体:",
    ),
];

/// What a scan found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Summary {
    files: u64,
    bytes: u64,
    /// `bytes` is an estimate: movies are trimmed only when packaged.
    about: bool,
    missing: usize,
    missing_fonts: usize,
}

enum Request {
    Scan(u64, PackOptions),
    Package(PackOptions, PathBuf, bool),
}

enum Reply {
    Scanned(u64, Result<Summary, String>),
    Progress(usize, usize, String),
    /// Packaged: what to reveal and the warnings; `Err("")` when cancelled.
    Done(Result<(PathBuf, Vec<String>), String>),
}

/// The worker owning the copy of the project.
struct Worker {
    requests: mpsc::Sender<Request>,
    replies: Mutex<mpsc::Receiver<Reply>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl std::fmt::Debug for Worker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Worker").finish_non_exhaustive()
    }
}

/// The open Package Project dialog (its options, then its progress).
#[derive(Clone, Debug)]
pub struct PackageProjectDialog {
    sources: Sources,
    selected_comps: Vec<PrimPath>,
    queued_comps: Vec<PrimPath>,
    reduce: bool,
    trim: bool,
    handles: f64,
    reencode: bool,
    /// Collect Fonts.
    fonts: bool,
    /// Index into [`FORMATS`]: 0 `.baez`, 1 a folder with a `.bae` and its
    /// footage.
    format: usize,
    reveal: bool,
    location: Option<PathBuf>,
    name: String,
    /// Started on the first frame (it copies the project then).
    worker: Option<Arc<Worker>>,
    asked: u64,
    scanned_for: Option<PackOptions>,
    summary: Option<Result<Summary, String>>,
    /// Packaging: files done, files in all, the file at hand.
    packaging: Option<(usize, usize, String)>,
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
    let file = cx.resources.get::<ProjectFile>();
    let location = file.and_then(|f| f.get());
    let named = file.and_then(|f| f.named());
    let name = named.as_deref().and_then(Path::file_stem).map_or_else(
        || tr("Untitled Project").to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let dialogs = super::shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(super::Dialog::PackageProject(Box::new(
            PackageProjectDialog::new(selected_comps, queued_comps, location, name),
        )));
    }
}

impl PackageProjectDialog {
    fn new(
        selected_comps: Vec<PrimPath>,
        queued_comps: Vec<PrimPath>,
        location: Option<PathBuf>,
        name: String,
    ) -> Self {
        PackageProjectDialog {
            sources: Sources::All,
            selected_comps,
            queued_comps,
            reduce: false,
            trim: true,
            handles: 30.0,
            reencode: false,
            fonts: true,
            format: 0,
            reveal: true,
            location,
            name,
            worker: None,
            asked: 0,
            scanned_for: None,
            summary: None,
            packaging: None,
        }
    }

    /// The packing options; `None` when the choice has no comps.
    fn options(&self) -> Option<PackOptions> {
        let roots = match self.sources {
            Sources::SelectedComps => self.selected_comps.clone(),
            Sources::QueuedComps => self.queued_comps.clone(),
            _ => Vec::new(),
        };
        if matches!(self.sources, Sources::SelectedComps | Sources::QueuedComps) && roots.is_empty()
        {
            return None;
        }
        Some(PackOptions {
            roots,
            include_unused: self.sources == Sources::All,
            reduce: self.reduce && self.sources != Sources::All,
            trim: self.trim.then(|| TrimOptions {
                handle_frames: self.handles.clamp(0.0, 100_000.0).round() as u32,
                mode: if self.reencode {
                    TrimMode::Reencode
                } else {
                    TrimMode::PreferPassthrough
                },
                ..TrimOptions::default()
            }),
            fonts: if self.fonts {
                FontPolicy::Embed
            } else {
                FontPolicy::Record
            },
            ..PackOptions::default()
        })
    }

    /// Draws the dialog; `false` when it closed.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let worker = self
            .worker
            .get_or_insert_with(|| {
                let open = cx.resources.get::<bae_blocks::OpenBlocks>();
                let blocks = open.and_then(|open| open.get());
                spawn(cx.stage, blocks, self.location.clone(), ctx.clone())
            })
            .clone();
        if !self.poll(cx, &worker) {
            return false;
        }
        if let Some((done, total, file)) = self.packaging.clone() {
            return progress(ctx, &worker, done, total, &file);
        }
        let options = self.options();
        if options != self.scanned_for {
            self.scanned_for.clone_from(&options);
            self.summary = None;
            if let Some(options) = options.clone() {
                self.asked += 1;
                let _ = worker.requests.send(Request::Scan(self.asked, options));
            }
        }
        let id = Id::new("bae-ui-motion.package-project");
        let shown = dialog::window(ctx, id, tr(TITLE), |ui| {
            ui.set_min_width(380.0);
            ui.horizontal(|ui| {
                ui.label(tr("Collect Source Files:"));
                let labels: Vec<&str> = SOURCES.iter().map(|(_, l)| tr(l)).collect();
                let mut i = SOURCES
                    .iter()
                    .position(|(s, _)| *s == self.sources)
                    .unwrap_or(0);
                if bae_ui::widgets::dropdown(ui, id.with("sources"), &mut i, &labels, 180.0)
                    .changed()
                {
                    self.sources = SOURCES[i].0;
                }
            });
            ui.add_enabled_ui(self.sources != Sources::All, |ui| {
                let mut reduce = self.reduce && self.sources != Sources::All;
                if bae_ui::widgets::checkbox(ui, &mut reduce, tr("Reduce Project")).changed() {
                    self.reduce = reduce;
                }
            });
            dialog::group(ui, tr("Footage"), |ui| {
                bae_ui::widgets::checkbox(ui, &mut self.trim, tr("Consolidate and Trim"))
                    .on_hover_text(tr(
                        "Package only the parts of movies and image sequences the comps use.",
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
                        );
                        ui.scope(|ui| {
                            ui.set_max_width(340.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(tr(REENCODE_NOTE))
                                        .small()
                                        .color(bae_ui::theme::color::TEXT_DIM),
                                )
                                .wrap(),
                            );
                        });
                    });
                });
            });
            bae_ui::widgets::checkbox(ui, &mut self.fonts, tr("Collect Fonts"))
                .on_hover_text(tr(FONTS_NOTE));
            ui.horizontal(|ui| {
                ui.label(tr("Save As:"));
                let labels: Vec<&str> = FORMATS.iter().map(|l| tr(l)).collect();
                let width = bae_ui::widgets::dropdown_fit_width(ui, &labels);
                bae_ui::widgets::dropdown(ui, id.with("format"), &mut self.format, &labels, width);
            });
            ui.add_space(6.0);
            match &self.summary {
                Some(Ok(s)) => {
                    let text = if s.about {
                        "{n} file(s) (about {size}) will be packaged."
                    } else {
                        "{n} file(s) ({size}) will be packaged."
                    };
                    ui.label(
                        tr(text)
                            .replace("{n}", &s.files.to_string())
                            .replace("{size}", &crate::project::format_bytes(s.bytes)),
                    );
                    if s.missing > 0 {
                        ui.label(
                            tr("Warning: {n} item(s) are missing.")
                                .replace("{n}", &s.missing.to_string()),
                        );
                    }
                    if s.missing_fonts > 0 {
                        ui.label(tr("Project has missing fonts."));
                    }
                }
                Some(Err(e)) => {
                    ui.label(e.as_str());
                }
                None if options.is_some() => {
                    ui.label(tr(DETERMINING));
                }
                None => {}
            }
            super::no_history_note(ui);
            ui.add_space(6.0);
            let reveal = if cfg!(windows) {
                "Reveal in Explorer when finished"
            } else {
                "Reveal in Finder when finished"
            };
            bae_ui::widgets::checkbox(ui, &mut self.reveal, tr(reveal));
            ui.add_space(6.0);
            dialog::buttons_labeled(ui, options.is_some(), tr("Package..."), tr("Cancel"))
        });
        match shown {
            Some(Outcome::Ok) => match options {
                Some(options) => self.start(cx, &worker, options),
                None => true,
            },
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// Reads the worker's replies; `false` when the dialog is done.
    fn poll(&mut self, cx: &PanelContext<'_>, worker: &Worker) -> bool {
        let replies = worker.replies.lock().unwrap();
        loop {
            match replies.try_recv() {
                Ok(Reply::Scanned(n, result)) if n == self.asked => self.summary = Some(result),
                Ok(Reply::Scanned(..)) => {}
                Ok(Reply::Progress(done, total, file)) => {
                    self.packaging = Some((done, total, file));
                }
                Ok(Reply::Done(result)) => {
                    drop(replies);
                    match result {
                        Ok((path, warnings)) => {
                            if self.reveal {
                                bae_platform::reveal(&path);
                            }
                            if !warnings.is_empty() {
                                let mut message = tr("Packaged with warnings:").to_owned();
                                for w in warnings {
                                    message.push_str("\n• ");
                                    message.push_str(&w);
                                }
                                super::alert(cx, tr(TITLE), message);
                            }
                        }
                        Err(message) if message.is_empty() => {}
                        Err(message) => super::alert(cx, tr(TITLE), message),
                    }
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) if self.packaging.is_some() => return false,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // (Without its worker it would wait for ever.)
                    let failed = || Err(tr(FAILED).to_owned());
                    self.summary.get_or_insert_with(failed);
                    return true;
                }
            }
        }
    }

    /// Asks where, then hands the work to the worker.
    fn start(&mut self, cx: &PanelContext<'_>, worker: &Worker, options: PackOptions) -> bool {
        let folder = self.format == 1;
        let request = SaveRequest {
            title: tr(TITLE).to_owned(),
            filters: if folder {
                Vec::new()
            } else {
                vec![(tr("BAE Package").to_owned(), vec!["baez".to_owned()])]
            },
            directory: self
                .location
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned),
            file_name: if folder {
                self.name.clone()
            } else {
                format!("{}.baez", self.name)
            },
        };
        let Some(mut path) = SharedFilePicker::save(cx.resources, &request) else {
            return true;
        };
        if folder {
            // The project's file in the folder chosen, by the same name.
            let name = path.file_name().unwrap_or_default().to_owned();
            path.push(name);
            path.as_mut_os_string().push(".bae");
        } else if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("baez"))
        {
            path.as_mut_os_string().push(".baez");
        }
        if worker
            .requests
            .send(Request::Package(options, path, folder))
            .is_err()
        {
            super::alert(cx, tr(TITLE), tr(FAILED).to_owned());
            return false;
        }
        self.packaging = Some((0, 0, String::new()));
        true
    }
}

/// The progress window; Cancel stops the worker, which removes what it
/// wrote and answers (the dialog closes then).
fn progress(ctx: &egui::Context, worker: &Worker, done: usize, total: usize, file: &str) -> bool {
    let id = Id::new("bae-ui-motion.package-project.progress");
    let shown = dialog::window(ctx, id, tr(TITLE), |ui| {
        ui.set_min_width(360.0);
        if file.is_empty() {
            ui.label(tr(DETERMINING));
        } else {
            ui.label(
                tr("Packaging “{file}” ({n})...")
                    .replace("{file}", file)
                    .replace("{n}", &format!("{}/{total}", done + 1)),
            );
        }
        ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32));
        ui.add_space(4.0);
        let stopping = worker.stop.load(Ordering::Acquire);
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
        worker.stop.store(true, Ordering::Release);
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
    true
}

/// Starts the worker: it materializes a copy of the project, then scans and
/// packages as asked until the dialog goes away.
fn spawn(
    stage: &bae_model::Stage,
    blocks: Option<bae_blocks::Blocks>,
    location: Option<PathBuf>,
    ui: egui::Context,
) -> Arc<Worker> {
    let read = stage.snapshot_reader();
    let (requests, incoming) = mpsc::channel::<Request>();
    let (tx, replies) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let worker = Arc::new(Worker {
        requests,
        replies: Mutex::new(replies),
        stop: stop.clone(),
    });
    let spawned = std::thread::Builder::new()
        .name("package-project".into())
        .spawn(move || {
            let stage = match read() {
                Ok(stage) => stage,
                Err(e) => {
                    let _ = tx.send(Reply::Done(Err(format!("{}\n\n{e}", tr(FAILED)))));
                    ui.request_repaint();
                    return;
                }
            };
            let manifest = location.as_deref().and_then(bae_package::read_manifest);
            while let Ok(first) = incoming.recv() {
                // Only the newest scan matters; packaging wins over scans.
                let mut request = first;
                while let Ok(next) = incoming.try_recv() {
                    if matches!(request, Request::Scan(..)) {
                        request = next;
                    }
                }
                let source = PackSource {
                    manifest: manifest.as_ref(),
                    ..PackSource::stage(&stage, location.as_deref()).with_blocks(blocks.as_ref())
                };
                match request {
                    Request::Scan(n, options) => {
                        let result = bae_package::scan(&source, &options)
                            .map(|r| summary(&r))
                            .map_err(|e| e.to_string());
                        let _ = tx.send(Reply::Scanned(n, result));
                    }
                    Request::Package(options, path, folder) => {
                        let progress = |done: usize, total: usize, file: &str| {
                            let name = file.rsplit('/').next().unwrap_or(file).to_owned();
                            let _ = tx.send(Reply::Progress(done, total, name));
                            ui.request_repaint();
                        };
                        let source = source.with_progress(&progress, &stop);
                        let written = if folder {
                            bae_package::collect_files(&source, &path, &options)
                        } else {
                            bae_package::pack(
                                &source,
                                &path,
                                &options,
                                WriteOptions { overwrite: true },
                            )
                        };
                        let result = match written {
                            Ok(report) => Ok((path, warnings(&report))),
                            Err(PackageError::Cancelled) => Err(String::new()),
                            Err(e) => Err(format!("{}\n\n{e}", tr(FAILED))),
                        };
                        let _ = tx.send(Reply::Done(result));
                    }
                }
                ui.request_repaint();
            }
        });
    if spawned.is_err() {
        tracing::warn!("package project: could not start the worker");
    }
    worker
}

fn summary(report: &PackageReport) -> Summary {
    Summary {
        files: report.stats.files,
        bytes: report.stats.expected_bytes,
        about: report.stats.expected_bytes != report.stats.asset_bytes,
        missing: report.stats.missing,
        missing_fonts: report.missing_fonts().count(),
    }
}

/// What a package or a collected folder (`collect_files`) went without, in the
/// UI's language and by name.
pub(super) fn warnings(report: &PackageReport) -> Vec<String> {
    let fonts = |keep: &dyn Fn(FontStatus) -> bool| -> String {
        report
            .fonts
            .iter()
            .filter(|f| keep(f.status))
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let missing = || {
        let name = |a: &bae_package::AssetReport| {
            let name = a.name.clone();
            name.unwrap_or_else(|| a.path.name().to_owned())
        };
        let names: Vec<String> = report.missing().map(name).collect();
        let named = &names[..names.len().min(NAMED)];
        let more = names.len() - named.len();
        let more = match more {
            0 => String::new(),
            _ => tr(" and {n} more").replace("{n}", &more.to_string()),
        };
        format!("{} {}{more}", tr(NOT_FOUND), named.join(", "))
    };
    report
        .warnings
        .iter()
        .map(|w| match w.code {
            WarningCode::MissingAssets => missing(),
            WarningCode::ExternalProjects => {
                let projects = report.external_projects.join(", ");
                format!("{} {projects}", tr(OTHER_PROJECTS))
            }
            WarningCode::TrimNotAvailable
            | WarningCode::TrimFailed
            | WarningCode::TrimNotSmaller
            | WarningCode::MissingPixels
            | WarningCode::MissingOriginals => {
                let which = w.message.split_once(": ").map_or("", |(_, which)| which);
                let why = match w.code {
                    WarningCode::TrimNotAvailable => NOT_TRIMMED,
                    WarningCode::TrimFailed => TRIM_FAILED,
                    WarningCode::MissingPixels => NO_PIXELS,
                    WarningCode::MissingOriginals => NO_ORIGINALS,
                    _ => NOT_SMALLER,
                };
                format!("{} {which}", tr(why))
            }
            WarningCode::MissingFonts => format!(
                "{} {}",
                tr("Project has missing fonts."),
                fonts(&|s| s == FontStatus::Missing)
            ),
            WarningCode::FontsNotEmbedded => {
                let recorded = fonts(&|s| s == FontStatus::Recorded);
                let refused = fonts(&|s| matches!(s, FontStatus::NotEmbeddable | FontStatus::System));
                if refused.is_empty() {
                    format!(
                        "{} {recorded}",
                        tr("Fonts recorded by name only; the receiver needs them installed:")
                    )
                } else {
                    format!(
                        "{} {refused}",
                        tr("Fonts not packaged (their license does not allow it, or fonts of the system):")
                    )
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The choices map to the packing options: Reduce Project only for the
    /// comp choices, trimming with its handle frames, nothing to package for
    /// For Selected Comps without a selected comp.
    #[test]
    fn choices_map_to_pack_options() {
        let comp = PrimPath::new("/comps/A").unwrap();
        let mut d = PackageProjectDialog::new(vec![comp.clone()], Vec::new(), None, "Shot".into());
        d.reduce = true;
        d.handles = 12.0;
        d.reencode = true;
        let all = d.options().unwrap();
        assert!(all.include_unused && !all.reduce);
        let trim = all.trim.unwrap();
        assert_eq!((trim.handle_frames, trim.mode), (12, TrimMode::Reencode));
        d.sources = Sources::SelectedComps;
        let selected = d.options().unwrap();
        assert!(selected.reduce && !selected.include_unused);
        assert_eq!(selected.roots, [comp]);
        d.sources = Sources::QueuedComps;
        assert_eq!(d.options(), None);
        d.sources = Sources::AllComps;
        d.trim = false;
        assert!(d.options().unwrap().trim.is_none());
        // Collect Fonts, on by default.
        assert_eq!(d.options().unwrap().fonts, FontPolicy::Embed);
        d.fonts = false;
        assert_eq!(d.options().unwrap().fonts, FontPolicy::Record);
    }

    /// Packages a project with a footage file into one `.baez` on the worker.
    #[test]
    fn packages_on_the_worker() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.png");
        std::fs::write(&clip, b"not really a png").unwrap();
        let mut stage = bae_model::Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        reg.execute(
            &mut stage,
            &author,
            "item.import",
            serde_json::json!({"files": [{"path": clip, "name": "clip.png"}]}),
        )
        .unwrap();
        let worker = spawn(&stage, None, None, egui::Context::default());
        let out = dir.path().join("Shot.baez");
        let package = || {
            let request = Request::Package(PackOptions::default(), out.clone(), false);
            worker.requests.send(request).unwrap();
            let replies = worker.replies.lock().unwrap();
            let limit = std::time::Duration::from_secs(30);
            loop {
                if let Reply::Done(result) = replies.recv_timeout(limit).unwrap() {
                    break result.unwrap();
                }
            }
        };
        assert_eq!(package(), (out.clone(), Vec::new()));
        let pkg = bae_package::PackageReader::open(&out).unwrap();
        assert!(pkg.contains("assets/clip.png"));
        // Without the file it says which one is not in it.
        std::fs::remove_file(&clip).unwrap();
        let missing = format!("{} clip.png", tr(NOT_FOUND));
        assert_eq!(package(), (out.clone(), vec![missing]));
    }
}

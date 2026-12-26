//! File ▸ Import ▸ Import Adobe Premiere Project… (and Final Cut Pro XML and
//! OpenTimelineIO, which File ▸ Import ▸ File… and dropped files hand here
//! too): the file is read on a thread; with several sequences in it AE's
//! dialog asks which, and whether the sound comes too. `timeline.import` makes
//! the comps (one undo step). What did not come over is worked out on the
//! thread and shown in the same report as an AE project's.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use bae_interop_edit::{Choice, Timeline};
use bae_ui::dialog::{self, Outcome};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::widgets::menu_dropdown;
use bae_ui::{PanelContext, tr};
use egui::Id;
use serde_json::json;

use super::{Dialog, fields};

/// A file being read.
pub(crate) type Pending = mpsc::Receiver<Result<ImportTimeline, String>>;

/// The dialog: a timeline that was read, and what of it to import.
#[derive(Clone, Debug)]
pub struct ImportTimeline {
    file: PathBuf,
    timeline: Arc<Timeline>,
    /// The entry of its menu: 0 for all sequences.
    chosen: usize,
    audio: bool,
}

/// Asks for the file.
pub(crate) fn import(cx: &PanelContext<'_>) {
    use bae_interop_edit::{OTIO, PRPROJ, XML};
    let filter = |name: &str, kinds: &[&str]| {
        let kinds = kinds.iter().map(|k| (*k).to_owned()).collect();
        (tr(name).to_owned(), kinds)
    };
    let request = OpenRequest {
        title: tr(TITLE).to_owned(),
        filters: vec![
            filter("Editing Projects", &[PRPROJ, XML, OTIO]),
            filter("Adobe Premiere Project", &[PRPROJ]),
            filter("Final Cut Pro XML", &[XML]),
            filter("OpenTimelineIO", &[OTIO]),
        ],
        multiple: false,
        folders: false,
    };
    let files = SharedFilePicker::open(cx.resources, &request);
    if let Some(file) = files.into_iter().next() {
        import_path(cx, &file);
    }
}

/// Reads `file` (see [`bae_interop_edit::is_timeline_file`]) and goes on once
/// it is there.
pub(crate) fn import_path(cx: &PanelContext<'_>, file: &Path) {
    let file = file.to_owned();
    let (tx, rx) = mpsc::channel();
    let read = move || {
        let read = bae_interop_edit::read_once(&file).map_err(|e| {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            format!("“{name}”: {}", tr(&e.to_string()))
        });
        let _ = tx.send(read.map(|timeline| ImportTimeline::new(file, timeline)));
        bae_gpu::warm_up::request_redraw();
    };
    let thread = std::thread::Builder::new().name("bae-timeline-read".into());
    if thread.spawn(read).is_ok() {
        let dialogs = super::shared(cx.resources);
        dialogs.lock().timelines.push_back(rx);
    }
}

/// The dialog of a file that has been read. One sequence is imported as it is.
pub(super) fn ready(
    pending: &mut std::collections::VecDeque<Pending>,
    cx: &mut PanelContext<'_>,
) -> (Option<Dialog>, Option<super::ae_import::Pending>) {
    let read = match pending.front().map(mpsc::Receiver::try_recv) {
        Some(Ok(read)) => read,
        Some(Err(mpsc::TryRecvError::Empty)) | None => return (None, None),
        Some(Err(mpsc::TryRecvError::Disconnected)) => {
            pending.pop_front();
            return (None, None);
        }
    };
    pending.pop_front();
    match read {
        Ok(d) if d.timeline.sequences.len() == 1 => (None, d.run(cx)),
        Ok(d) => (Some(Dialog::ImportTimeline(Box::new(d))), None),
        Err(message) => {
            let title = tr(TITLE).to_owned();
            (Some(Dialog::Alert { title, message }), None)
        }
    }
}

impl ImportTimeline {
    fn new(file: PathBuf, timeline: Arc<Timeline>) -> Self {
        // The one sequence that is in no other, if there is only one.
        let chosen = match timeline.top_sequences()[..] {
            [only] => only + 1,
            _ => 0,
        };
        ImportTimeline {
            file,
            timeline,
            chosen,
            audio: true,
        }
    }

    pub(super) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        dialogs: &super::SharedDialogs,
    ) -> bool {
        let id = Id::new("bae-ui-motion.import-timeline");
        let shown = dialog::window(ctx, id, tr("Import Project"), |ui| {
            fields::rows(ui);
            let label = tr("Select Sequence:");
            let column = dialog::widest(ui, &[label]);
            ui.set_width(column + 290.0);
            dialog::row(ui, column, label, |ui| {
                let all = tr("All Sequences").to_owned();
                let names = self.timeline.sequences.iter().map(|s| s.name.clone());
                let names: Vec<String> = std::iter::once(all).chain(names).collect();
                let items: Vec<Option<&String>> = names.iter().map(Some).collect();
                let (id, now) = (id.with("sequence"), &names[self.chosen]);
                if let Some(i) = menu_dropdown(ui, id, now, &items, 270.0, label) {
                    self.chosen = i;
                }
            });
            bae_ui::widgets::checkbox(ui, &mut self.audio, tr("Import Audio"));
            fields::buttons(ui, true)
        });
        match shown {
            Some(Outcome::Ok) => {
                let report = self.run(cx);
                let mut d = dialogs.lock();
                d.ae_report = report.or(d.ae_report.take());
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// Imports what is chosen; the report comes when it is worked out.
    fn run(&self, cx: &mut PanelContext<'_>) -> Option<super::ae_import::Pending> {
        let choice = Choice {
            sequences: self.chosen.checked_sub(1).map(|i| vec![i]),
            audio: self.audio,
            ..Choice::default()
        };
        let mut params = json!({ "file": self.file, "audio": self.audio });
        if let Some(sequences) = &choice.sequences {
            params["indexes"] = json!(sequences);
        }
        if let Some(dir) = super::ae_import::project_dir(cx) {
            params["project_dir"] = json!(dir);
        }
        cx.invoke_with("timeline.import", params);
        let effects = super::ae_import::ae_effect_lookup(cx.resources);
        let (tx, rx) = mpsc::channel();
        let (timeline, file) = (self.timeline.clone(), self.file.clone());
        let report = move || {
            let report = bae_interop_edit::preview(&timeline, &file, &choice, &effects);
            let _ = tx.send(report.map_err(|e| e.to_string()));
            bae_gpu::warm_up::request_redraw();
        };
        let thread = std::thread::Builder::new().name("bae-timeline-report".into());
        thread.spawn(report).is_ok().then_some(rx)
    }
}

const TITLE: &str = "Import Adobe Premiere Project";

/// English strings of the dialog (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    TITLE,
    "Editing Projects",
    "Adobe Premiere Project",
    "Final Cut Pro XML",
    "OpenTimelineIO",
    "Import Project",
    "Select Sequence:",
    "All Sequences",
    "Import Audio",
];

/// Chinese strings (AE's Simplified Chinese terms), and what an import says
/// about what did not come over.
pub(crate) const ZH: &[(&str, &str)] = &[
    (TITLE, "导入 Adobe Premiere 项目"),
    ("Editing Projects", "剪辑项目"),
    ("Adobe Premiere Project", "Adobe Premiere 项目"),
    ("Final Cut Pro XML", "Final Cut Pro XML"),
    ("OpenTimelineIO", "OpenTimelineIO"),
    ("Import Project", "导入项目"),
    // The command's name.
    ("Import Premiere Project", "导入 Premiere 项目"),
    ("Select Sequence:", "选择序列："),
    ("All Sequences", "所有序列"),
    ("Import Audio", "导入音频"),
    ("Not brought over", "没有带过来的内容"),
    (
        "Everything in the project came over.",
        "项目的内容已全部导入。",
    ),
    ("not brought over", "没有带过来"),
    ("there is no sequence in it", "里面没有序列"),
    (
        "not a Premiere project, a Final Cut Pro XML or an OpenTimelineIO file",
        "不是 Premiere 项目、Final Cut Pro XML 或 OpenTimelineIO 文件",
    ),
    (
        "an effect on the whole track: not brought over",
        "加在整条轨道上的效果：没有带过来",
    ),
    (
        "a transition BAE does not have: a cut, with a layer marker where it was",
        "BAE 没有这个过渡：改成直接切换，原来的位置有图层标记",
    ),
    ("shown as a cross dissolve", "按交叉溶解显示"),
    (
        "the linked After Effects comp was not found: a placeholder here",
        "找不到动态链接的 After Effects 合成：这里是占位符",
    ),
    (
        "BAE has nothing for it: not brought over",
        "BAE 没有对应的设置：没有带过来",
    ),
    (
        "a multi-camera source: all its cameras are there, one above the other",
        "多机位源：所有机位都在，上下叠放",
    ),
    (
        "needs one clip on the matte's track all along: not brought over",
        "遮罩轨道上要一直只有一个片段：没有带过来",
    ),
    (
        "cut out after its other effects here",
        "这里先做它的其他效果，再套遮罩",
    ),
    (
        "made in Premiere itself: not brought over",
        "在 Premiere 里直接做的内容：没有带过来",
    ),
    (
        "a transparent picture: a white solid here",
        "透明视频：这里是白色纯色",
    ),
    (
        "offline in the project: a placeholder here",
        "在项目里就是脱机的：这里是占位符",
    ),
    (
        "its masks: the effect is everywhere here",
        "效果自己的蒙版没有带过来：这里作用于整个画面",
    ),
    (
        "turned off: its mask is on here",
        "原来是关闭的：这里的蒙版是打开的",
    ),
    (
        "an effect on sound: not brought over",
        "音频效果：没有带过来",
    ),
    (
        "the track's volume moves: not brought over",
        "轨道音量有动画：没有带过来",
    ),
    (
        "not in the file: 1920 × 1080 is used",
        "文件里没有写：用 1920 × 1080",
    ),
];

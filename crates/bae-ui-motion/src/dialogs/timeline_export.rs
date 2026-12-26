//! File ▸ Export ▸ Export Adobe Premiere Project…: the active comp as a
//! timeline Premiere opens, Final Cut Pro XML or OpenTimelineIO. Footage that
//! is only placed keeps its file; the rest is rendered with its transparency
//! into a folder next to it (`<file> Media`), with a progress window.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_interop_edit::{
    Abilities, Exported, OTIO, OTIO_CAN, PRPROJ, PRPROJ_CAN, XML, XML_CAN, from_comp, otio, prproj,
    xmeml,
};
use bae_model::PrimPath;
use bae_model::asset::AssetFile;
use bae_ui::dialog::{self, Outcome};
use bae_ui::files::{SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use egui::Id;

use crate::layer_render::{LayerRenderer, movie_format, room_for, size_of};
use crate::session::SharedSession;

const TITLE: &str = "Export Adobe Premiere Project";

enum Update {
    Frame,
    End(Result<bool, String>),
}

struct Running {
    updates: mpsc::Receiver<Update>,
    stop: Arc<AtomicBool>,
    done: usize,
    total: usize,
    /// What did not go along, said when it is finished.
    notes: Vec<String>,
}

/// The progress window.
#[derive(Clone)]
pub struct ExportTimeline(Arc<Mutex<Running>>);

impl std::fmt::Debug for ExportTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ExportTimeline")
    }
}

/// The menu command (`params.comp`: a comp path, `params.path`: the file).
pub(crate) fn run(cx: &PanelContext<'_>, session: &SharedSession, params: &serde_json::Value) {
    let named = params["comp"].as_str().and_then(|c| PrimPath::new(c).ok());
    let active = || crate::common::active_comp(cx.stage, session).map(|c| c.path);
    // None is open: the one selected in the Project panel, or the only one.
    let selected = || {
        let s = session.lock();
        let is_comp = |p: &&PrimPath| bae_motion::query::comp_info(cx.stage, p).is_some();
        s.selected_items.iter().find(is_comp).cloned()
    };
    let only = || match &bae_motion::query::comps(cx.stage)[..] {
        [only] => Some(only.clone()),
        _ => None,
    };
    let comp = named.or_else(active).or_else(selected).or_else(only);
    let Some(comp) = comp else {
        super::alert(cx, tr(TITLE), tr("Open a composition first.").to_owned());
        return;
    };
    let Some(info) = bae_motion::query::comp_info(cx.stage, &comp) else {
        return;
    };
    let Some(path) = target(cx, params, &info.name) else {
        return;
    };
    let can = if has_extension(&path, OTIO) {
        OTIO_CAN
    } else if has_extension(&path, PRPROJ) {
        PRPROJ_CAN
    } else {
        XML_CAN
    };
    match start(cx, &comp, path, can) {
        Ok(Some(running)) => {
            let dialog = ExportTimeline(Arc::new(Mutex::new(running)));
            super::open(cx.resources, super::Dialog::ExportTimeline(dialog));
        }
        Ok(None) => {}
        Err(e) => super::alert(cx, tr(TITLE), e),
    }
}

fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn target(cx: &PanelContext<'_>, params: &serde_json::Value, name: &str) -> Option<PathBuf> {
    if let Some(p) = params["path"].as_str() {
        return Some(PathBuf::from(p));
    }
    let project = crate::common::project_place(cx.resources);
    let filter = |name: &str, ext: &str| (tr(name).to_owned(), vec![ext.to_owned()]);
    let request = SaveRequest {
        title: tr(TITLE).to_owned(),
        filters: vec![
            filter("Final Cut Pro XML", XML),
            filter("OpenTimelineIO", OTIO),
            filter("Adobe Premiere Project", PRPROJ),
        ],
        directory: project
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned),
        file_name: format!("{}.{XML}", name.replace(['/', '\\', ':'], "_")),
    };
    let mut path = SharedFilePicker::save(cx.resources, &request)?;
    if path.extension().is_none() {
        path.set_extension(XML);
    }
    Some(path)
}

fn start(
    cx: &PanelContext<'_>,
    comp: &PrimPath,
    path: PathBuf,
    can: Abilities,
) -> Result<Option<Running>, String> {
    let Some(mut made) = from_comp(cx.stage, comp, can) else {
        return Err(tr("The composition has nothing to export.").to_owned());
    };
    let notes = made
        .timeline
        .sequences
        .iter()
        .flat_map(|s| s.notes.iter().map(move |n| (s, n)))
        .map(|(s, n)| format!("{} ▸ {}: {}", s.name, n.what, tr(n.detail)))
        .collect::<Vec<_>>();
    let folder = media_folder(&path);
    let mut names = Names::default();
    let copies = find_files(cx, &mut made, &folder, &mut names);
    if made.renders.is_empty() && copies.is_empty() {
        write(&path, &made)?;
        said(cx, &notes);
        return Ok(None);
    }
    name_files(&mut made, &folder, &mut names);
    let rendered: u64 = made.renders.iter().map(|r| size_of(r, cx.stage)).sum();
    let size = |c: &(PathBuf, PathBuf)| std::fs::metadata(&c.0).map_or(0, |m| m.len());
    room_for(&folder, rendered + copies.iter().map(size).sum::<u64>())?;
    let total = made.renders.iter().map(|r| frames(cx, r)).sum();
    let layers = LayerRenderer::later(cx.resources);
    let snapshot = cx.stage.snapshot_reader();
    let (tx, updates) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let work = move || {
        bae_gpu::warm_up::lower_priority();
        let end = || -> Result<bool, String> {
            let failed = |e: std::io::Error| format!("{}: {e}", folder.display());
            std::fs::create_dir_all(&folder).map_err(failed)?;
            for (from, to) in &copies {
                std::fs::copy(from, to).map_err(failed)?;
            }
            let Some(layers) = layers(&stopped)? else {
                return Ok(false);
            };
            let mut stage = snapshot().map_err(|e| e.to_string())?;
            for r in &made.renders {
                let file = made.timeline.sources[r.source].path.clone();
                let file = PathBuf::from(file.unwrap_or_default());
                let mut frame = || {
                    let _ = tx.send(Update::Frame);
                };
                if !layers.render(&mut stage, r, &file, &stopped, &mut frame)? {
                    return Ok(false);
                }
            }
            write(&path, &made)?;
            Ok(true)
        };
        let _ = tx.send(Update::End(end()));
        bae_gpu::warm_up::request_redraw();
    };
    let thread = std::thread::Builder::new().name("bae-timeline-export".into());
    thread.spawn(work).map_err(|e| e.to_string())?;
    Ok(Some(Running {
        updates,
        stop,
        done: 0,
        total,
        notes,
    }))
}

/// Says where the footage is now. What is packed in the project has no file
/// that stays: those to copy, and where to.
fn find_files(
    cx: &PanelContext<'_>,
    made: &mut Exported,
    folder: &Path,
    names: &mut Names,
) -> Vec<(PathBuf, PathBuf)> {
    let found = crate::footage_status::found(cx.resources);
    let mut copies: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (i, item) in &made.footage {
        let Some(view) = cx.stage.prim(item) else {
            continue;
        };
        let Some(mut file) = found.file(&view) else {
            continue;
        };
        let packed = AssetFile::from_prim(&view).is_some_and(|f| f.is_embedded());
        if packed {
            let copy = match copies.iter().find(|c| c.0 == file) {
                Some((_, copy)) => copy.clone(),
                None => {
                    let part = |p: Option<&std::ffi::OsStr>| {
                        p.unwrap_or_default().to_string_lossy().into_owned()
                    };
                    let name = names.own(&part(file.file_stem()), &part(file.extension()));
                    let copy = folder.join(name);
                    copies.push((file, copy.clone()));
                    copy
                }
            };
            file = copy;
        }
        made.timeline.sources[*i].path = Some(file.to_string_lossy().into_owned());
    }
    copies
}

fn frames(cx: &PanelContext<'_>, r: &bae_interop_edit::Render) -> usize {
    if r.still {
        return 1;
    }
    let info = bae_motion::query::comp_info(cx.stage, &r.comp);
    info.map_or(0, |i| {
        i.frame_rate.time_to_frame(r.to - r.from).max(1) as usize
    })
}

/// (`Main.xml Media`: the same comp in another format is rendered in other
/// pieces.)
fn media_folder(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name} Media"))
}

/// The names in the folder with the renders. (Those that differ in nothing
/// but capitals are the same file on a Mac and on Windows.)
#[derive(Default)]
struct Names(std::collections::HashSet<String>);

impl Names {
    /// `stem.ext`, with a number where that is there already.
    fn own(&mut self, stem: &str, ext: &str) -> String {
        let named = |n: usize| match n {
            1 => format!("{stem}.{ext}"),
            n => format!("{stem} ({n}).{ext}"),
        };
        let free = (1..).map(named).find(|n| self.0.insert(n.to_lowercase()));
        free.expect("numbers do not end")
    }
}

/// The files the renders get.
fn name_files(made: &mut Exported, folder: &Path, names: &mut Names) {
    for r in &made.renders {
        let source = &mut made.timeline.sources[r.source];
        let ext = if r.still {
            "png"
        } else {
            movie_format().extension()
        };
        let clean = |c: char| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        };
        let name: String = stem_of(&source.name).chars().map(clean).collect();
        let file = names.own(name.trim(), ext);
        source.path = Some(folder.join(&file).to_string_lossy().into_owned());
        source.name = file;
    }
}

/// A layer's name without the extension it has from its file.
fn stem_of(name: &str) -> &str {
    let is_extension = |e: &str| {
        matches!(e.len(), 3 | 4)
            && e.bytes().all(|b| b.is_ascii_alphanumeric())
            && e.starts_with(|c: char| c.is_ascii_alphabetic())
    };
    match name.rsplit_once('.') {
        Some((stem, e)) if is_extension(e) && !stem.is_empty() => stem,
        _ => name,
    }
}

fn write(path: &Path, made: &Exported) -> Result<(), String> {
    let t = &made.timeline;
    let file = if has_extension(path, OTIO) {
        otio::write(t).into_bytes()
    } else if has_extension(path, PRPROJ) {
        prproj::write(t)
    } else {
        xmeml::write(t).into_bytes()
    };
    std::fs::write(path, file).map_err(|e| {
        tr("Could not write {path}: {error}")
            .replace("{path}", &path.display().to_string())
            .replace("{error}", &e.to_string())
    })
}

/// What did not go along (the first 12).
fn said(cx: &PanelContext<'_>, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    let mut message = tr("Exported, but this is different:").to_owned();
    for n in notes.iter().take(12) {
        message.push_str("\n• ");
        message.push_str(n);
    }
    if notes.len() > 12 {
        message.push_str("\n…");
    }
    super::alert(cx, tr(TITLE), message);
}

impl ExportTimeline {
    pub(super) fn ui(&self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let Ok(mut job) = self.0.lock() else {
            return false;
        };
        loop {
            match job.updates.try_recv() {
                Ok(Update::Frame) => job.done += 1,
                Ok(Update::End(result)) => {
                    match result {
                        Ok(true) => said(cx, &job.notes),
                        Ok(false) => {}
                        Err(e) => super::alert(cx, tr(TITLE), e),
                    }
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
        let id = Id::new("bae-ui-motion.export-timeline");
        let shown = dialog::window(ctx, id, tr("Rendering for Premiere"), |ui| {
            ui.set_min_width(320.0);
            let done = job.done as f32 / job.total.max(1) as f32;
            ui.add(egui::ProgressBar::new(done));
            let stop = ui.horizontal(|ui| ui.button(tr("Cancel")).clicked()).inner;
            let esc = dialog::keys(ui.ctx(), false) == Outcome::Cancel;
            stop || esc
        });
        if shown == Some(true) {
            job.stop.store(true, Ordering::Release);
            return false;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        true
    }
}

/// English strings (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    TITLE,
    "Open a composition first.",
    "The composition has nothing to export.",
    "Exported, but this is different:",
    "Rendering for Premiere",
    "The disk is too full: about {needed} GB are needed, {free} GB are free.",
];

pub(crate) const ZH: &[(&str, &str)] = &[
    (TITLE, "导出 Adobe Premiere 项目"),
    (
        "The composition has nothing to export.",
        "这个合成没有可以导出的内容。",
    ),
    (
        "Exported, but this is different:",
        "已导出，下面这些有出入：",
    ),
    ("Rendering for Premiere", "正在为 Premiere 渲染"),
    (
        "The disk is too full: about {needed} GB are needed, {free} GB are free.",
        "磁盘空间不够：大约需要 {needed} GB，只剩 {free} GB。",
    ),
    (
        "switched off, and would have to be rendered: left out",
        "图层是关闭的，又要渲染才能带过去：没有导出",
    ),
    (
        "its sound: time remapping has none",
        "用了时间重映射，没有声音",
    ),
    (
        "a level of its own on each channel: the left one's",
        "左右声道音量不同：用左声道的",
    ),
    ("its audio levels: not in this format", "这种格式不能带音量"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_files_get_one_name() {
        let mut names = Names::default();
        let mut own = |stem: &str| names.own(stem, "mov");
        assert_eq!(own("Shot"), "Shot.mov");
        assert_eq!(own("SHOT"), "SHOT (2).mov");
        assert_eq!(own("shot"), "shot (3).mov");
        assert_eq!(own("Ärger"), "Ärger.mov");
        assert_eq!(own("ÄRGER"), "ÄRGER (2).mov");
        assert_eq!(stem_of("clip_a.mov"), "clip_a");
        assert_eq!(stem_of("Title v1.2"), "Title v1.2");
        assert_eq!(stem_of(".mov"), ".mov");
        let folder = |file: &str| media_folder(Path::new(file));
        assert_eq!(folder("/a/Main.xml"), Path::new("/a/Main.xml Media"));
        assert_ne!(folder("/a/Main.xml"), folder("/a/Main.otio"));
    }
}

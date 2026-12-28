//! File > Export for other applications: the sequence in front as Final Cut Pro XML,
//! OpenTimelineIO, an edit decision list or a Premiere project, its markers as a list, and the
//! footage as an Avid log. Comps and text are rendered into a folder beside the file. What
//! Premiere writes was not compared; its windows are PR-EXPORT-EDL-101, PR-EXPORT-MARKERS-101
//! and the system's own.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bae_interop_edit::edl;
use bae_interop_edit::files::{self, Names};
use bae_interop_edit::{EDL, Exported, OTIO, PRPROJ, Render, XML, ale, from_sequence};
use bae_model::{AssetFile, FrameRate, PrimPath, PrimType, Stage, Time, TimeRange};
use bae_render::AssetFiles;
use bae_render::export::ExportFormat;
use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde_json::Value as Json;

use super::{Captions, End, Exports, Film, Fit, Maker, Of, Wish, file_name, usual_folder};
use crate::session::SharedEdit;
use crate::timecode::{timecode, typed};

pub(crate) const EXCHANGE: &str = "edit.exchange";
pub(crate) const EDL_WINDOW: &str = "pr.export_edl";
pub(crate) const MARKERS_WINDOW: &str = "pr.export_markers";

/// What is written: how the action calls it, its extension, and what that is.
const KINDS: [(&str, &str, &str); 5] = [
    ("xml", XML, "Final Cut Pro XML"),
    ("otio", OTIO, "OpenTimelineIO"),
    ("edl", EDL, "EDL"),
    ("prproj", PRPROJ, "Premiere project"),
    ("ale", "ale", "Avid Log Exchange"),
];

/// The pictures with transparency that move, as this system writes them.
const MOVIE: ExportFormat = match cfg!(target_os = "macos") {
    true => ExportFormat::ProRes4444,
    // (BAE makes it itself.)
    false => ExportFormat::QuickTimeAnimation,
};

/// Asks where, and writes what `params.as` says. (Nothing is held while that window waits.)
pub(crate) fn run(shared: &SharedEdit, cx: &mut PanelContext<'_>, params: &Json) {
    let own = {
        let mut session = shared.lock();
        session.sync(cx.stage);
        let is = |p: &&PrimPath| bae_edit::query::is_sequence(cx.stage, p);
        // (A selection is what is selected in the project.)
        let chosen = session.items.iter().find(is).cloned();
        let chosen = chosen.filter(|_| params["as"] == "prproj");
        let sequence = chosen.or_else(|| session.active.clone());
        sequence.and_then(|s| Some(bae_edit::Timeline::read(cx.stage, &s)?.sequence))
    };
    let kind = params["as"].as_str().unwrap_or_default();
    if kind == "markers" {
        return markers(cx, own.as_ref(), params);
    }
    let Some((_, ext, title)) = KINDS.iter().find(|(k, ..)| *k == kind) else {
        return;
    };
    if *ext == "ale" {
        return footage(cx, own.map(|s| s.frame_rate), title);
    }
    let Some(own) = own else {
        return cx.notice("No sequence is open.");
    };
    let Some(file) = ask(cx, &own.name, ext, tr(title)) else {
        return;
    };
    let Some(made) = from_sequence(cx.stage, &own.path, files::abilities(&file)) else {
        return cx.notice("There is nothing in the sequence to export.");
    };
    let Some(exports) = cx.resources.get::<Exports>().cloned() else {
        return;
    };
    let start = params["start"].as_str();
    let start = start.and_then(|t| typed(own.frame_rate, t, Time::ZERO, Time::ZERO));
    let title = params["title"].as_str().map(str::to_owned);
    let number = params["video"]
        .as_str()
        .and_then(|n| n.parse::<usize>().ok());
    let list = edl::Options {
        video: number.unwrap_or(1).saturating_sub(1),
        title: title.filter(|t| !t.trim().is_empty()),
        start,
    };
    exports.exchange(cx, made, file, list);
}

/// Where a file with this name and extension goes.
fn ask(cx: &PanelContext<'_>, name: &str, ext: &str, what: &str) -> Option<PathBuf> {
    let request = SaveRequest {
        title: tr("Export").to_owned(),
        filters: vec![(what.to_owned(), vec![ext.to_owned()])],
        directory: Some(usual_folder(cx.resources)),
        file_name: format!("{}.{ext}", file_name(name)),
    };
    let file = SharedFilePicker::save(cx.resources, &request)?;
    if { file.extension() }.is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return Some(file);
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    Some(file.with_file_name(format!("{name}.{ext}")))
}

fn write(cx: &mut PanelContext<'_>, file: &Path, text: &str) {
    match std::fs::write(file, text) {
        Ok(()) => cx.notice(format!("{} {}", tr("Exported:"), file.display())),
        Err(why) => cx.notice(format!("{}: {why}", file.display())),
    }
}

/// The files of the project as a table.
fn footage(cx: &mut PanelContext<'_>, rate: Option<FrameRate>, title: &str) {
    let items = cx.stage.prims_of(&PrimType::ASSET).to_vec();
    let sources = bae_interop_edit::sources(cx.stage, &items);
    if !sources.iter().any(|s| s.path.is_some()) {
        return cx.notice("There is no footage in the project.");
    }
    let project = cx.resources.get::<ProjectFile>().and_then(|p| p.get());
    let name = project.as_deref().and_then(Path::file_stem);
    let name = name.map_or_else(|| tr("Untitled").to_owned(), |n| n.to_string_lossy().into());
    if let Some(file) = ask(cx, &name, "ale", title) {
        let text = ale::write(&sources, rate.unwrap_or(FrameRate::FPS_25));
        write(cx, &file, &text);
    }
}

/// The markers of the sequence as a list.
fn markers(cx: &mut PanelContext<'_>, of: Option<&bae_edit::query::SequenceInfo>, params: &Json) {
    let Some(s) = of else {
        return cx.notice("No sequence is open.");
    };
    let all = bae_edit::query::markers(cx.stage, &s.path);
    if all.is_empty() {
        return cx.notice("There are no markers in the sequence.");
    }
    let kind = params["kind"].as_str().unwrap_or("html");
    let own = params["name"].as_str().filter(|n| !n.trim().is_empty());
    let name = own.unwrap_or(&s.name);
    let Some(file) = ask(cx, name, kind, &kind.to_uppercase()) else {
        return;
    };
    let rows = all.iter().map(|m| {
        let of = cx.stage.prim(&m.path);
        let of = of.and_then(|v| Some(v.value("marker:type")?.as_str()?.to_owned()));
        let kind = match of.as_deref() {
            Some("chapter") => "Chapter",
            Some("web_link") => "Web Link",
            Some("flash_cue") => "Flash Cue Point",
            _ => "Comment",
        };
        let at = |t: Time| timecode(s.frame_rate, t);
        let from = m.time + s.start_timecode;
        [
            m.name.clone(),
            m.comment.clone(),
            at(from),
            at(from + m.duration),
            at(m.duration),
            tr(kind).to_owned(),
        ]
    });
    let rows: Vec<[String; 6]> = rows.collect();
    let text = table(kind, &s.name, &rows);
    write(cx, &file, &text);
}

const COLUMNS: [&str; 6] = [
    "Marker Name",
    "Description",
    "In Point",
    "Out Point",
    "Duration",
    "Marker Type",
];

/// A web page, values with commas between them, or with tabs.
fn table(kind: &str, title: &str, rows: &[[String; 6]]) -> String {
    let head = COLUMNS.map(|c| tr(c).to_owned());
    let all = std::iter::once(&head).chain(rows);
    match kind {
        // (With a mark at its beginning, so that Excel takes it for Unicode.)
        "csv" => {
            let quoted = |s: &String| format!("\"{}\"", s.replace('"', "\"\""));
            let line = |r: &[String; 6]| r.each_ref().map(quoted).join(",") + "\r\n";
            std::iter::once("\u{feff}".to_owned())
                .chain(all.map(line))
                .collect()
        }
        "txt" => {
            let plain = |s: &String| s.replace(['\t', '\r', '\n'], " ");
            let line = |r: &[String; 6]| r.each_ref().map(plain).join("\t") + "\r\n";
            all.map(line).collect()
        }
        _ => {
            let safe = |s: &str| {
                let s = s.replace('&', "&amp;").replace('<', "&lt;");
                s.replace('\n', "<br>")
            };
            let mut out = format!(
                "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{0}</title>\n\
                 <style>body{{font-family:sans-serif}}td,th{{padding:4px 12px;text-align:left;vertical-align:top}}</style>\n\
                 </head>\n<body>\n<h1>{0}</h1>\n<table>\n",
                safe(title)
            );
            for (i, row) in all.enumerate() {
                let tag = if i == 0 { "th" } else { "td" };
                let cells = row
                    .each_ref()
                    .map(|c| format!("<{tag}>{}</{tag}>", safe(c)));
                out += &format!("<tr>{}</tr>\n", cells.concat());
            }
            out + "</table>\n</body>\n</html>\n"
        }
    }
}

/// A timeline for others that is made now.
struct Order {
    maker: Maker,
    made: Exported,
    file: PathBuf,
    list: edl::Options,
    /// What does not go along.
    notes: Vec<String>,
}

fn frames(stage: &Stage, r: &Render) -> usize {
    let own = bae_edit::query::source(stage, &r.comp).and_then(|s| s.frame_rate);
    match own.filter(|_| !r.still) {
        Some(rate) => rate.time_to_frame(r.to - r.from).max(1) as usize,
        None => 1,
    }
}

impl Exports {
    fn exchange(
        &self,
        cx: &mut PanelContext<'_>,
        made: Exported,
        file: PathBuf,
        list: edl::Options,
    ) {
        let maker = self.maker(cx);
        if !made.renders.is_empty() && maker.gpu.is_none() {
            return cx.notice("There is no graphics card to export with.");
        }
        let all = made.timeline.sequences.iter();
        let notes = all.flat_map(|s| s.notes.iter().map(move |n| (s, n)));
        let notes = notes.map(|(s, n)| format!("{} ▸ {}: {}", s.name, n.what, tr(n.detail)));
        let order = Order {
            notes: notes.collect(),
            maker,
            file: file.clone(),
            list,
            made,
        };
        let long = order.made.renders.iter().map(|r| frames(cx.stage, r));
        let long = long.sum();
        self.work(cx, super::EXPORTS, file, long, move |stop, done| {
            order.run(stop, done)
        });
    }
}

impl Order {
    fn run(self, stop: &Arc<AtomicBool>, done: &AtomicUsize) -> End {
        let written = self.write(stop, done);
        written.unwrap_or_else(End::Failed)
    }

    fn write(self, stop: &Arc<AtomicBool>, done: &AtomicUsize) -> Result<End, String> {
        let Order {
            maker,
            mut made,
            file,
            list,
            mut notes,
        } = self;
        let mut stage = (maker.read)().map_err(|e| e.to_string())?;
        let folder = files::media_folder(&file);
        let mut names = Names::default();
        let assets = AssetFiles::open(maker.project.as_deref());
        let copies = files::found(&mut made, &folder, &mut names, |item| {
            let own = AssetFile::from_prim(&stage.prim(item)?)?;
            let there = assets.resolve_file(&own).ok().flatten()?;
            Some((there, own.is_embedded()))
        });
        files::name_renders(&mut made, &folder, &mut names, MOVIE.extension());
        if !(copies.is_empty() && made.renders.is_empty()) {
            let failed = |e: std::io::Error| format!("{}: {e}", folder.display());
            std::fs::create_dir_all(&folder).map_err(failed)?;
            for (from, to) in &copies {
                std::fs::copy(from, to).map_err(failed)?;
            }
        }
        for r in &made.renders {
            let source = &made.timeline.sources[r.source];
            let (Some(gpu), Some(path)) = (maker.gpu.clone(), &source.path) else {
                continue;
            };
            let rate = source.frame_rate.unwrap_or(FrameRate::FPS_25);
            let (w, h) = source.size.unwrap_or((1920, 1080));
            let to = if r.still {
                r.from + rate.frame_duration()
            } else {
                r.to
            };
            let of = Of {
                path: r.comp.clone(),
                name: source.name.clone(),
                size: [w, h],
                rate,
                range: TimeRange::new(r.from, to),
                says: false,
            };
            let wish = Wish {
                format: if r.still { ExportFormat::Png } else { MOVIE },
                size: [w, h],
                rate,
                bit_rate: None,
                sound: source.has_audio.then_some((48_000, 24, 2)),
                captions: Captions::None,
                fit: Fit::default(),
            };
            let film = Film {
                gpu,
                kit: maker.kit.clone(),
                project: maker.project.clone(),
                of,
                wish,
                file: PathBuf::from(path),
            };
            match film.run(&mut stage, stop, done) {
                End::Made(missing) => notes.extend(missing),
                other => return Ok(other),
            }
        }
        if stop.load(Ordering::Acquire) {
            return Ok(End::Stopped);
        }
        let is_list = file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(EDL));
        let bytes = match is_list {
            true => edl::write(&made.timeline, &list).into_bytes(),
            false => files::bytes(&file, &made.timeline),
        };
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        // (A window has room for so many.)
        let more = notes.len().saturating_sub(12);
        notes.truncate(12);
        if more > 0 {
            notes.push(tr("… and {} more").replace("{}", &more.to_string()));
        }
        Ok(End::Made(notes))
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Premiere project", "Premiere 项目"),
    ("Export Frame", "导出帧"),
    ("There is no picture to export.", "没有可以导出的画面。"),
    ("Creating proxies", "正在创建代理"),
    ("The proxies are made", "代理已经做好"),
    ("Attach Proxies", "连接代理"),
    ("No film is selected.", "没有选中视频。"),
    ("This file cannot be read.", "这个文件读不了。"),
    ("There are no proxies in the project.", "工程里没有代理。"),
    ("Proxies are shown now.", "现在显示代理。"),
    ("The full resolution is shown now.", "现在显示原始分辨率。"),
    ("Choose Location...", "选择位置..."),
    ("Looking for cuts", "正在查找剪切点"),
    ("Shots", "镜头"),
    ("Tracking the mask", "正在跟踪蒙版"),
    ("No mask is selected.", "没有选中蒙版。"),
    (
        "Only a mask on a film can be tracked.",
        "只能跟踪影片上的蒙版。",
    ),
    (
        "The playhead is not on the clip.",
        "播放指示器不在这个剪辑上。",
    ),
    (
        "The mask could not be tracked any further.",
        "再往后找不到蒙版里的内容了，跟踪停在这里。",
    ),
    ("{} cuts were found.", "找到 {} 个剪切点。"),
    ("There is no footage in the project.", "工程里没有素材。"),
    ("There are no markers in the sequence.", "序列里没有标记。"),
    ("… and {} more", "……还有 {} 条"),
    ("Marker Name", "标记名称"),
    ("Description", "描述"),
    ("Marker Type", "标记类型"),
    ("Chapter", "章节"),
    ("Web Link", "Web 链接"),
    ("Flash Cue Point", "Flash 提示点"),
    (
        "a source of BAE's own: left out",
        "BAE 自己的素材：没有导出",
    ),
    (
        "position, size, turning and opacity: not in this format",
        "位置、大小、旋转和不透明度：这种格式不能带",
    ),
    (
        "keys with eases: evenly in this format",
        "关键帧的缓动：这种格式只能匀速",
    ),
    (
        "time remapping: left out, it plays at its speed",
        "时间重映射：没有导出，按剪辑的速度播放",
    ),
    (
        "a frame that is held: not in this format, it plays",
        "定格：这种格式不能带，会照常播放",
    ),
    (
        "transitions: not in this format, a cut",
        "过渡：这种格式暂时不能带，成了硬切",
    ),
    (
        "too little of the source for its transition: shorter",
        "素材不够做完整的过渡：缩短了",
    ),
    ("effects do not go along", "效果不能带过去"),
    ("masks do not go along", "蒙版不能带过去"),
    (
        "its blend mode: not in this format",
        "混合模式：这种格式没有",
    ),
    (
        "a scale for each side: the height's",
        "宽和高缩放不同：用高度的",
    ),
    (
        "captions: they are exported as a file of their own",
        "字幕：请用“导出 > 字幕”单独导出",
    ),
    ("its audio levels: not in this format", "这种格式不能带音量"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_as_a_table() {
        let row = [
            "One, \"1\"",
            "a < b\nc",
            "00:00:01:00",
            "00:00:02:00",
            "00:00:01:00",
            "Comment",
        ];
        let rows = [row.map(str::to_owned)];
        let csv = table("csv", "Cut", &rows);
        let line = csv.lines().nth(1).unwrap();
        assert!(line.starts_with("\"One, \"\"1\"\"\",\"a < b"), "{csv}");
        let txt = table("txt", "Cut", &rows);
        assert!(txt.contains("One, \"1\"\ta < b c\t00:00:01:00\t"), "{txt}");
        let html = table("html", "Cut", &rows);
        assert!(html.contains("<td>a &lt; b<br>c</td>"), "{html}");
    }

    /// Everything that is said of an export has Chinese.
    #[test]
    fn the_notes_have_chinese() {
        bae_ui::i18n::register(ZH);
        for (text, _) in ZH {
            assert!(bae_ui::i18n::has_translation(text), "{text}");
        }
    }
}

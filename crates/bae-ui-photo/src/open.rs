//! File ▸ Open: a project, or a .psd file as a document of the project there is; and Save a Copy,
//! which writes one. Both on another thread.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bae_app::Resources;
use bae_blocks::OpenBlocks;
use bae_interop_photo::{Note, What, command};
use bae_ui::files::{OpenRequest, SaveRequest, SharedFilePicker};
use bae_ui::i18n::tr;
use bae_ui::{Actions, Invocation, PanelContext};
use serde_json::json;

use crate::state;

pub const OPEN: &str = "photo.open_files";
pub const SAVE_A_COPY: &str = "photo.save_a_copy";

/// A project grows by as much as the file is: beyond this it is said.
const LARGE: u64 = 500 << 20;

pub fn is_photo(file: &std::path::Path) -> bool {
    let extension = file.extension().unwrap_or_default();
    ["psd", "psb"]
        .iter()
        .any(|e| extension.eq_ignore_ascii_case(e))
}

fn say(actions: &Actions, text: String) {
    let notice = bae_ui::action::ids::NOTICE;
    actions.send(Invocation::with_params(notice, json!({ "text": text })));
}

/// Opens the files that `params` names (`paths`), or asks for some.
pub fn act(resources: &Resources, params: &serde_json::Value) {
    let named = params.get("paths").and_then(|p| p.as_array());
    match named {
        Some(paths) => {
            let paths = paths.iter().filter_map(|p| p.as_str());
            open_all(resources, paths.map(PathBuf::from).collect());
        }
        None => ask(resources),
    }
}

/// Files that were dropped on the window.
pub fn dropped(ui: &egui::Ui, cx: &mut PanelContext<'_>) {
    let files: Vec<PathBuf> = ui.input(|i| {
        let files = i.raw.dropped_files.iter();
        files.map(|f| f.path().to_owned()).collect()
    });
    if files.is_empty() {
        return;
    }
    bae_ui::drag::take_files(ui.ctx());
    let opens =
        |file: &PathBuf| is_photo(file) || bae_model::project::is_named_project_or_package(file);
    match files.iter().find(|f| !opens(f)) {
        Some(other) => {
            let name = other.file_name().unwrap_or_default().to_string_lossy();
            cx.notice(
                tr("{file} cannot be opened here yet, only .psd and .psb").replace("{file}", &name),
            );
        }
        None => open_all(cx.resources, files),
    }
}

/// Asks for files and opens them.
fn ask(resources: &Resources) {
    let request = OpenRequest {
        title: tr("Open").to_owned(),
        filters: vec![(
            tr("Documents").into(),
            ["psd", "psb", "bps", "bae", "baez"]
                .map(String::from)
                .to_vec(),
        )],
        multiple: true,
        folders: false,
    };
    open_all(resources, SharedFilePicker::open(resources, &request));
}

fn open_all(resources: &Resources, files: Vec<PathBuf>) {
    for file in files {
        match resources.get::<Actions>() {
            // A project takes the place of the one that is open.
            Some(actions) if !is_photo(&file) => {
                let open = bae_ui::action::ids::OPEN_PROJECT;
                actions.send(Invocation::with_params(open, json!({ "path": file })));
                return;
            }
            _ => open(resources, file),
        }
    }
}

pub fn open(resources: &Resources, file: PathBuf) {
    let Some(actions) = resources.get::<Actions>().cloned() else {
        return;
    };
    let Some(blocks) = resources.get::<OpenBlocks>().and_then(OpenBlocks::get) else {
        return;
    };
    let run = move || {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let size = file.metadata().map_or(0, |m| m.len());
        if size > LARGE {
            let text = tr(
                "The project grows by {size} MB: it keeps {file}, so that it can be written back",
            );
            let text = text.replace("{size}", &(size >> 20).to_string());
            say(&actions, text.replace("{file}", &name));
        }
        match command::open_file(&file, &blocks, &mut |_, _| true) {
            Ok(opened) => {
                let kept = kept(&opened.notes);
                let read = command::read_ahead(opened);
                let params = json!({ "file": file, "read": read });
                actions.send(Invocation::with_params("photo.open", params));
                if let Some(kept) = kept {
                    say(&actions, kept);
                }
            }
            Err(error) => {
                tracing::warn!("{name}: {error}");
                let text = tr("{file} could not be opened: {error}");
                say(
                    &actions,
                    text.replace("{file}", &name).replace("{error}", &error),
                );
            }
        }
    };
    in_background("bae-photo-open", run);
}

/// Asks where, and writes the document in front.
pub fn save_a_copy(cx: &PanelContext<'_>) {
    let photo = state::of(cx.resources).lock().photo(cx.stage);
    let info = photo.and_then(|p| bae_photo::query::photo_info(cx.stage, &p));
    let blocks = cx.resources.get::<OpenBlocks>().and_then(OpenBlocks::get);
    let actions = cx.resources.get::<Actions>().cloned();
    let (Some(info), Some(blocks), Some(actions)) = (info, blocks, actions) else {
        return;
    };
    let large = info.size.iter().any(|v| *v > 30_000);
    let kind = if large { "psb" } else { "psd" };
    let request = SaveRequest {
        title: tr("Save a Copy").to_owned(),
        filters: vec![("Photoshop".into(), vec![kind.to_owned()])],
        directory: None,
        file_name: format!("{}.{kind}", info.name),
    };
    let Some(mut to) = SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    if !is_photo(&to) {
        let mut name = to.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{kind}"));
        to.set_file_name(name);
    }
    let stage = cx.stage.reading_copy();
    let run = move || {
        let name = to
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let text = match command::save_file(&stage, &info.path, &blocks, &to) {
            Ok(notes) => match not_written(&notes) {
                Some(list) => tr("{file} is saved. Not in it yet: {list}").replace("{list}", &list),
                None => tr("{file} is saved").to_owned(),
            },
            Err(error) => {
                tracing::warn!("{name}: {error}");
                tr("{file} could not be saved: {error}").replace("{error}", &error)
            }
        };
        say(&actions, text.replace("{file}", &name));
    };
    in_background("bae-photo-save", run);
}

fn in_background(name: &str, run: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(run) {
        tracing::warn!("{name}: {error}");
    }
}

/// How many of each, as one line.
fn list(all: impl Iterator<Item = &'static str>) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    all.for_each(|what| *counts.entry(what).or_default() += 1);
    let one = |(what, count): (&&'static str, &usize)| format!("{} {count}", tr(what));
    let all: Vec<String> = counts.iter().map(one).collect();
    (!all.is_empty()).then(|| all.join(tr(", ")))
}

fn not_written(notes: &[Note]) -> Option<String> {
    list(notes.iter().filter_map(|note| match note.what {
        What::NotWritten("original") => Some("what BAE does not know (the opened file is gone)"),
        What::NotWritten("position") => Some("moved texts, shapes and smart objects"),
        What::NotWritten("mask") => Some("masks beside a vector mask"),
        What::NotWritten(_) => Some("layers of another kind"),
        _ => None,
    }))
}

/// What is said about what is not as in Photoshop; `None`: all of it is.
fn kept(notes: &[Note]) -> Option<String> {
    let seen = list(notes.iter().filter_map(|note| match &note.what {
        What::AsItWas(key) => Some(match key.as_str() {
            "TySh" => "texts",
            "SoLd" | "SoLE" | "PlLd" => "smart objects",
            _ => "shapes and fills",
        }),
        _ => None,
    }));
    let hidden = list(notes.iter().filter_map(|note| match &note.what {
        What::Hidden(key) => Some(match key.as_str() {
            "lfx2" | "lmfx" | "lrFX" => "layer styles",
            "vmsk" | "vsms" => "vector masks",
            _ => "adjustments",
        }),
        _ => None,
    }));
    let seen =
        seen.map(|l| tr("Shown as they look, not editable yet: {list}").replace("{list}", &l));
    let hidden = hidden.map(|l| tr("Kept, not shown yet: {list}").replace("{list}", &l));
    let all: Vec<String> = seen.into_iter().chain(hidden).collect();
    (!all.is_empty()).then(|| all.join(tr(". ")))
}

pub const ZH: &[(&str, &str)] = &[
    ("Open", "打开"),
    ("Documents", "文档"),
    ("Save a Copy", "存储副本"),
    (
        "{file} cannot be opened here yet, only .psd and .psb",
        "{file} 现在还打不开，只能打开 .psd 和 .psb",
    ),
    (
        "{file} could not be opened: {error}",
        "打不开 {file}：{error}",
    ),
    (
        "{file} could not be saved: {error}",
        "{file} 没存成：{error}",
    ),
    ("{file} is saved", "{file} 存好了"),
    (
        "{file} is saved. Not in it yet: {list}",
        "{file} 存好了。还写不进去的：{list}",
    ),
    (
        "The project grows by {size} MB: it keeps {file}, so that it can be written back",
        "工程会大 {size} MB：里面留着一份 {file}，存回去时没动过的才能照原样",
    ),
    (
        "Shown as they look, not editable yet: {list}",
        "能看、还不能改的：{list}",
    ),
    (
        "Kept, not shown yet: {list}",
        "留着、还显示不出来的：{list}",
    ),
    (", ", "、"),
    (". ", "。"),
    ("texts", "文字"),
    ("smart objects", "智能对象"),
    ("shapes and fills", "形状和填充"),
    ("layer styles", "图层样式"),
    ("vector masks", "矢量蒙版"),
    ("adjustments", "调整图层"),
    (
        "what BAE does not know (the opened file is gone)",
        "BAE 不认识的内容（打开的那个文件不在了）",
    ),
    (
        "moved texts, shapes and smart objects",
        "挪过的文字、形状、智能对象",
    ),
    ("masks beside a vector mask", "和矢量蒙版在一起的图层蒙版"),
    ("layers of another kind", "别的种类的图层"),
];

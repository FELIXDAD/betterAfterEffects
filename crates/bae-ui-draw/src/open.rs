//! File ▸ Open: a project, or an .ai file as a document of its own in the project there is. That is
//! read on another thread; the document is there when it is done.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::canvas::placing::Loaded;
use crate::i18n::tr;
use crate::state;
use bae_app::Resources;
use bae_blocks::OpenBlocks;
use bae_interop_ai::{AiImage, KeptKind, OpenedDrawing};
use bae_ui::files::{OpenRequest, ProjectFile, SharedFilePicker};
use bae_ui::{Actions, Invocation};
use serde_json::json;

pub const OPEN: &str = "draw.open";
// Covers in part: `ai:menu/AI Place`: pictures, always linked; no .ai, PDF and SVG, no options, nothing is replaced
pub const PLACE: &str = "draw.place";

/// The pictures that can be placed.
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "webp"];

/// Asks for pictures: the pointer has them then, until they are put somewhere.
pub fn place(resources: &Resources) {
    let request = pictures();
    let files = SharedFilePicker::open(resources, &request);
    let files: Vec<_> = files
        .into_iter()
        .filter_map(|f| loaded(resources, f))
        .collect();
    if !files.is_empty() {
        state::of(resources).lock().placing = files;
    }
}

/// `None`: it cannot be read, and that is said.
fn loaded(resources: &Resources, file: PathBuf) -> Option<Loaded> {
    match bae_interop_ai::place::look(&file) {
        Some(found) => Some(Loaded { file, found }),
        None => {
            say_no(resources, &file);
            None
        }
    }
}

fn say_no(resources: &Resources, file: &Path) {
    let Some(actions) = resources.get::<Actions>() else {
        return;
    };
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let text = tr("{file} cannot be opened or placed yet.").replace("{file}", &name);
    let notice = bae_ui::action::ids::NOTICE;
    actions.send(Invocation::with_params(notice, json!({ "text": text })));
}

/// Asks for files and opens them.
fn ask(resources: &Resources) {
    let request = OpenRequest {
        title: tr("Open").to_owned(),
        filters: vec![(
            tr("Documents").into(),
            ["ai", "bai", "bae", "baez"].map(String::from).to_vec(),
        )],
        multiple: true,
        folders: false,
    };
    all(resources, SharedFilePicker::open(resources, &request));
}

/// What a window to choose pictures asks for.
pub fn pictures() -> OpenRequest {
    OpenRequest {
        title: tr("Place").to_owned(),
        filters: vec![(
            tr("Pictures").into(),
            PICTURES.iter().map(|kind| (*kind).to_owned()).collect(),
        )],
        multiple: true,
        folders: false,
    }
}

/// [`OPEN`]: these files, or those the user chooses.
pub fn act(resources: &Resources, params: &serde_json::Value) {
    let files = params.get("paths").cloned();
    match files.and_then(|files| serde_json::from_value(files).ok()) {
        Some(files) => all(resources, files),
        None => ask(resources),
    }
}

pub fn is_art(file: &Path) -> bool {
    is(file, &["ai"])
}

fn all(resources: &Resources, files: Vec<PathBuf>) {
    for file in files {
        match resources.get::<Actions>() {
            // A project takes the place of the one that is open.
            Some(actions) if !is_art(&file) => {
                let open = bae_ui::action::ids::OPEN_PROJECT;
                actions.send(Invocation::with_params(open, json!({ "path": file })));
                return;
            }
            _ => open(resources, file),
        }
    }
}

fn is(file: &Path, kinds: &[&str]) -> bool {
    let kind = file.extension().unwrap_or_default().to_string_lossy();
    kinds.iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// Files that were let go of over the window are opened; of those that cannot be it is said. Those
/// it gives are pictures: they are placed where the pointer is.
pub fn dropped(ui: &egui::Ui, resources: &Resources) -> Vec<Loaded> {
    let files = ui.input(|i| {
        let files = i.raw.dropped_files.iter();
        files.map(|f| f.path().to_path_buf()).collect::<Vec<_>>()
    });
    if files.is_empty() {
        return Vec::new();
    }
    let known = |f: &PathBuf| is(f, &["ai", "bai", "bae", "baez"]);
    let (known, others): (Vec<_>, Vec<_>) = files.into_iter().partition(known);
    all(resources, known);
    let (pictures, others): (Vec<_>, Vec<_>) = others.into_iter().partition(|f| is(f, PICTURES));
    if let Some(other) = others.first() {
        say_no(resources, other);
    }
    let pictures = pictures.into_iter();
    pictures.filter_map(|f| loaded(resources, f)).collect()
}

pub fn open(resources: &Resources, file: PathBuf) {
    let Some(actions) = resources.get::<Actions>().cloned() else {
        return;
    };
    let project = resources.get::<ProjectFile>().and_then(ProjectFile::get);
    let blocks = resources.get::<OpenBlocks>().cloned();
    let spawned = std::thread::Builder::new()
        .name("bae-draw-open".into())
        .spawn(move || {
            let name = file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let say = |text: String| {
                let notice = bae_ui::action::ids::NOTICE;
                actions.send(Invocation::with_params(notice, json!({ "text": text })));
            };
            let opened = match bae_interop_ai::open_drawing_file(&file) {
                Ok((opened, own)) => {
                    keep(blocks.as_ref(), &opened.fingerprint, &own);
                    opened
                }
                Err(e) => {
                    tracing::warn!("{name}: {e}");
                    let text = tr("{file} could not be opened: {error}");
                    return say(text
                        .replace("{file}", &name)
                        .replace("{error}", &e.to_string()));
                }
            };
            let pictures = write_pictures(&opened, &folder(project.as_deref(), &file));
            let kept = kept(&opened);
            let params = json!({
                "file": file,
                "read": bae_interop_ai::read_ahead(opened),
                "pictures": pictures,
            });
            actions.send(Invocation::with_params("drawing.open", params));
            if let Some(kept) = kept {
                say(kept);
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("open: {e}");
    }
}

/// Keeps what is in a file for the program that it is from: what nobody changes is saved from there.
pub fn keep(blocks: Option<&OpenBlocks>, fingerprint: &str, own: &[u8]) {
    let Some(blocks) = blocks.and_then(OpenBlocks::get) else {
        return;
    };
    if let Err(e) = blocks.originals().put(fingerprint, "ai", own) {
        tracing::warn!("the original file is not kept: {e}");
    }
}

/// Where the pictures in a file go: beside the project, where whoever works on it too has them;
/// before it is saved, in BAE's data.
fn folder(project: Option<&Path>, file: &Path) -> PathBuf {
    let own = file.file_stem().unwrap_or_default();
    let beside = project.and_then(|p| Some((p.parent()?, p.file_stem()?)));
    let base = match beside {
        Some((dir, name)) => dir.join(format!("{} 素材", name.to_string_lossy())),
        None => bae_platform::AppDirs::resolve()
            .map_or_else(|_| std::env::temp_dir(), |dirs| dirs.data)
            .join("Pictures"),
    };
    base.join("Illustrator").join(own)
}

/// Those without a file of their own get one, by what is in them: the same picture is there once.
fn write_pictures(opened: &OpenedDrawing, folder: &Path) -> Vec<Option<PathBuf>> {
    let write = |picture: &AiImage| -> std::io::Result<Option<PathBuf>> {
        let Some(pixels) = picture.pixels.as_ref() else {
            return Ok(None);
        };
        std::fs::create_dir_all(folder)?;
        let [width, height] = picture.size;
        let mut out = Vec::new();
        let mut png = png::Encoder::new(&mut out, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_compression(png::Compression::Fastest);
        let mut png = png.write_header()?;
        png.write_image_data(pixels)?;
        png.finish()?;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&out, &mut hash);
        let name = format!("{:016x}.png", std::hash::Hasher::finish(&hash));
        let file = folder.join(name);
        if !file.exists() {
            std::fs::write(&file, out)?;
        }
        Ok(Some(file))
    };
    let pictures = opened.pictures.iter();
    let write = |picture| {
        write(picture).unwrap_or_else(|e| {
            tracing::warn!("a picture was not written: {e}");
            None
        })
    };
    pictures.map(write).collect()
}

/// What is said about what cannot be edited; `None`: all of it can.
fn kept(opened: &OpenedDrawing) -> Option<String> {
    let mut counts: BTreeMap<KeptKind, usize> = BTreeMap::new();
    for note in &opened.notes {
        *counts.entry(note.what).or_default() += 1;
    }
    if counts.is_empty() {
        return None;
    }
    let one = |(kind, count): (&KeptKind, &usize)| format!("{} {count}", tr(title(*kind)));
    let all: Vec<String> = counts.iter().map(one).collect();
    let text = tr("Shown as they look, not editable yet: {list}");
    Some(text.replace("{list}", &all.join(tr(", "))))
}

fn title(kind: KeptKind) -> &'static str {
    match kind {
        KeptKind::Appearance => "effects, brushes, styles",
        KeptKind::Blend => "blends",
        KeptKind::Envelope => "envelopes",
        KeptKind::LivePaint => "live paint groups",
        KeptKind::Plugin => "plug-in objects",
        KeptKind::Mesh => "gradient meshes",
        KeptKind::Pattern => "patterns (grey)",
        KeptKind::Gradient => "gradients (grey)",
        KeptKind::Picture => "pictures (missing)",
        KeptKind::Text => "texts with other settings",
        KeptKind::Symbol => "symbols (missing)",
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Open", "打开"),
    ("Place", "置入"),
    ("Place Pictures", "置入图片"),
    ("Pictures", "图片"),
    (
        "Make a document first, then put the picture on it.",
        "请先新建一份文档，再放图片。",
    ),
    ("Documents", "文档"),
    (
        "{file} could not be opened: {error}",
        "打不开 {file}：{error}",
    ),
    (
        "Shown as they look, not editable yet: {list}",
        "能看、还不能改的：{list}",
    ),
    (", ", "、"),
    ("effects, brushes, styles", "效果、画笔、图形样式"),
    ("blends", "混合"),
    ("envelopes", "封套"),
    ("live paint groups", "实时上色"),
    ("plug-in objects", "插件对象"),
    ("gradient meshes", "渐变网格"),
    ("patterns (grey)", "图案（灰色）"),
    ("gradients (grey)", "渐变（灰色）"),
    ("pictures (missing)", "图片（没读出来）"),
    ("texts with other settings", "文字（有的设置不一样）"),
    ("symbols (missing)", "符号（没读出来）"),
];

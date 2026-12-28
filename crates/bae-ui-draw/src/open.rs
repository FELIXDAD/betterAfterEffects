//! File ▸ Open: a project, or an .ai, PDF or SVG file as a document of its own in the project there is;
//! File ▸ Place: one of these, or a picture, in the document that is open. Artwork is read on another
//! thread; it is there when that is done.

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
// Covers in part: `ai:menu/AI Place`: never linked but for pictures, the first artboard or page only, no options, nothing is replaced
pub const PLACE: &str = "draw.place";
/// A file that was to be placed was read: the pointer has it now. Nobody else runs it.
pub const LOADED: &str = "draw.placing";
/// Artwork that was read goes into what is open (`art.place_artwork` without `within`).
pub const PUT: &str = "draw.put_artwork";

/// The pictures that can be placed.
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "webp"];
/// What has objects in it.
const ART: &[&str] = &["ai", "pdf", "svg"];
/// What opens as a project of its own.
const PROJECTS: &[&str] = &["bai", "bae", "baez"];

/// Asks for pictures and artwork: the pointer has them then, until they are put somewhere.
pub fn place(resources: &Resources) {
    let mut request = pictures();
    let mut kinds: Vec<String> = ART.iter().map(|kind| (*kind).to_owned()).collect();
    kinds.extend(request.filters[0].1.clone());
    request
        .filters
        .insert(0, (tr("Artwork and Pictures").into(), kinds));
    for file in SharedFilePicker::open(resources, &request) {
        if !is_art(&file) {
            let loaded = loaded(resources, file);
            state::of(resources).lock().placing.extend(loaded);
            continue;
        }
        let done = Invocation::with_params(LOADED, json!({ "file": file }));
        read_art(resources, file, done);
    }
}

/// [`LOADED`].
pub fn has_loaded(resources: &Resources, params: &serde_json::Value) {
    let of = |what: &str| params.get(what).cloned().unwrap_or_default();
    let file = serde_json::from_value(of("file"));
    let size = serde_json::from_value(of("size"));
    let pictures = serde_json::from_value(of("pictures"));
    if let (Ok(file), Ok(size), Some(read), Ok(pictures)) =
        (file, size, of("read").as_u64(), pictures)
    {
        let loaded = Loaded::art(file, size, read, pictures);
        state::of(resources).lock().placing.push(loaded);
    }
}

/// [`PUT`]: `centre` instead of `at`: the middle of its artboard is there.
pub fn put(cx: &mut bae_ui::PanelContext<'_>, params: &serde_json::Value) {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let mut params = params.clone();
    let Some(layer) = state.layer(cx.stage) else {
        let read = params.get("read").and_then(serde_json::Value::as_u64);
        read.into_iter().for_each(bae_interop_ai::forget_ahead);
        return;
    };
    let pair = |params: &serde_json::Value, what: &str| -> Option<[f64; 2]> {
        serde_json::from_value(params.get(what)?.clone()).ok()
    };
    if let (Some(at), Some(size)) = (pair(&params, "centre"), pair(&params, "size")) {
        params["at"] = json!([at[0] - size[0] / 2.0, at[1] - size[1] / 2.0]);
    }
    if let Some(all) = params.as_object_mut() {
        all.remove("centre");
        all.insert("within".into(), json!(layer));
    }
    state.select(Vec::new());
    state.select_new_after(cx.stage);
    cx.invoke_with("art.place_artwork", params);
}

/// `None`: it cannot be read, and that is said.
fn loaded(resources: &Resources, file: PathBuf) -> Option<Loaded> {
    match bae_interop_ai::place::look(&file) {
        Some(found) => Some(Loaded::picture(file, found)),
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
            [ART, PROJECTS]
                .concat()
                .into_iter()
                .map(String::from)
                .collect(),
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
    is(file, ART)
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

/// Files that were let go of over the window: projects are opened, and artwork where nothing is open;
/// else that is put at `at`, as soon as it is read, and the pictures, which this gives, now. Of those
/// that cannot be read it is said.
pub fn dropped(ui: &egui::Ui, resources: &Resources, at: Option<[f64; 2]>) -> Vec<Loaded> {
    let files = ui.input(|i| {
        let files = i.raw.dropped_files.iter();
        files.map(|f| f.path().to_path_buf()).collect::<Vec<_>>()
    });
    if files.is_empty() {
        return Vec::new();
    }
    let opens = |f: &PathBuf| is(f, PROJECTS) || at.is_none() && is_art(f);
    let (known, others): (Vec<_>, Vec<_>) = files.into_iter().partition(opens);
    all(resources, known);
    let (art, others): (Vec<_>, Vec<_>) = others.into_iter().partition(|f| is_art(f));
    for file in art {
        let done = Invocation::with_params(PUT, json!({ "file": file, "centre": at }));
        read_art(resources, file, done);
    }
    let (pictures, others): (Vec<_>, Vec<_>) = others.into_iter().partition(|f| is(f, PICTURES));
    if let Some(other) = others.first() {
        say_no(resources, other);
    }
    let pictures = pictures.into_iter();
    pictures.filter_map(|f| loaded(resources, f)).collect()
}

/// Runs `work` on a thread of its own. What it gives is said.
pub fn aside(
    resources: &Resources,
    name: &str,
    work: impl FnOnce(&Actions) -> Result<(), String> + Send + 'static,
) {
    let Some(actions) = resources.get::<Actions>().cloned() else {
        return;
    };
    let thread = std::thread::Builder::new()
        .name(name.into())
        // (As much as reading artwork has elsewhere: groups can be in groups very often.)
        .stack_size(16 << 20);
    let run = move || {
        if let Err(text) = work(&actions) {
            crate::save::say(&actions, &text);
        }
    };
    if let Err(e) = thread.spawn(run) {
        tracing::warn!("{name}: {e}");
    }
}

/// Reads `file` to be placed; `done` is run with what is known of it then.
fn read_art(resources: &Resources, file: PathBuf, mut done: Invocation) {
    let project = resources.get::<ProjectFile>().and_then(ProjectFile::get);
    aside(resources, "bae-draw-place", move |actions| {
        let (opened, _) = bae_interop_ai::open_drawing_file(&file).map_err(|e| no(&file, &e))?;
        let size = opened.artboards.first().and_then(|b| b.size);
        done.params["size"] = json!(size.unwrap_or([100.0; 2]));
        give(actions, opened, &folder(project.as_deref(), &file), done);
        Ok(())
    });
}

/// Runs `done` with `opened`: its number, and the files its pictures have now.
pub fn give(actions: &Actions, opened: OpenedDrawing, folder: &Path, mut done: Invocation) {
    done.params["pictures"] = json!(write_pictures(&opened, folder));
    let kept = kept(&opened);
    done.params["read"] = json!(bae_interop_ai::read_ahead(opened));
    actions.send(done);
    if let Some(kept) = kept {
        crate::save::say(actions, &kept);
    }
}

/// Why `file` is not opened.
fn no(file: &Path, error: &bae_interop_ai::Error) -> String {
    let name = crate::save::name(file);
    tracing::warn!("{name}: {error}");
    tr("{file} could not be opened: {error}")
        .replace("{file}", &name)
        .replace("{error}", &error.to_string())
}

pub fn open(resources: &Resources, file: PathBuf) {
    let project = resources.get::<ProjectFile>().and_then(ProjectFile::get);
    let blocks = resources.get::<OpenBlocks>().cloned();
    aside(resources, "bae-draw-open", move |actions| {
        let read = bae_interop_ai::open_drawing_file(&file);
        let (opened, own) = read.map_err(|e| no(&file, &e))?;
        // (Only Illustrator's own data are written back.)
        if !own.is_empty() {
            keep(blocks.as_ref(), &opened.fingerprint, &own);
        }
        let done = Invocation::with_params("drawing.open", json!({ "file": file }));
        give(actions, opened, &folder(project.as_deref(), &file), done);
        Ok(())
    });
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
pub fn folder(project: Option<&Path>, file: &Path) -> PathBuf {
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
    ("Place Artwork", "置入图稿"),
    ("Artwork and Pictures", "图稿和图片"),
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

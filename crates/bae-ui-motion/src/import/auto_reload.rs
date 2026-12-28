//! Scan linked footage when the application regains focus, and on File ▸
//! Scan for Changed Footage. All filesystem work runs on one worker.
use super::{ImportDefaults, Probed};
use bae_app::Resources;
use bae_interop_psd::{format::PsdFile, import::Document};
use bae_model::{AssetFile, PrimPath, Stage};
use bae_ui::PanelContext;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::SystemTime;

pub(super) struct Source {
    pub(super) item: PrimPath,
    pub(super) file: AssetFile,
    sequence: bool,
    mode: bae_media::SequenceMode,
    /// The part of the sequence its item is ([`bae_model::asset::sequence_part`]).
    part: Option<(i64, i64)>,
    /// Where the pictures of a 3D model are looked for.
    pictures: Option<PathBuf>,
    /// The size its item has.
    size: Option<[u32; 2]>,
    /// A 3D model of an AE project: where its layers go is not known yet.
    unplaced: bool,
}

impl Source {
    pub(super) fn of(stage: &Stage, item: &PrimPath) -> Option<Self> {
        let prim = stage.prim(item)?;
        if !prim.is_a(&bae_model::PrimType::ASSET) {
            return None;
        }
        let pixels = |attr: &str| match prim.value(attr) {
            Some(bae_model::Value::Int(v)) => u32::try_from(*v).ok(),
            _ => None,
        };
        Some(Self {
            file: AssetFile::from_prim(&prim)?,
            mode: super::sequence_mode(&prim),
            sequence: prim.value("kind").and_then(bae_model::Value::as_str) == Some("sequence"),
            part: bae_model::asset::sequence_part(&prim),
            pictures: crate::model_layers::pictures(&prim),
            size: pixels("width").zip(pixels("height")).map(|(w, h)| [w, h]),
            unplaced: prim.value("model:anchor").is_none()
                && bae_render::model::TopNode::of(&prim) == bae_render::model::TopNode::InLayer,
            item: item.clone(),
        })
    }

    /// Whether the project has the file as it is now (`current`). Of a Photoshop
    /// file its time counts alone: projects BAE up to 0.2.4 read from AE's have
    /// the size of the layer's picture for the file's.
    fn is_as_known(&self, current: &AssetFile, photoshop: bool) -> bool {
        if photoshop {
            return bae_model::asset::same_second(current.mtime_ms, self.file.mtime_ms);
        }
        current.size == self.file.size && current.mtime_ms == self.file.mtime_ms
    }
}

struct Scan {
    revision: u64,
    project: Option<PathBuf>,
    sources: Vec<Source>,
    defaults: ImportDefaults,
    focused: bool,
    /// Scan for Changed Footage: every item, whatever the preference.
    forced: bool,
    /// The footage of an After Effects project just opened ([`check_opened`]).
    opened: bool,
    /// Every file is read again, changed or not ([`read_again`]).
    again: bool,
    ctx: egui::Context,
}

struct Updated {
    source: Source,
    probed: Probed,
}

/// A changed Photoshop file, read once for all the items that are layers of it.
struct Layered {
    path: PathBuf,
    sources: Vec<Source>,
    read: Result<(Arc<PsdFile>, Document), String>,
}

/// The changed files of one scan (reloaded as one undo step; each Photoshop
/// file as one).
struct Batch {
    revision: u64,
    forced: bool,
    opened: bool,
    files: Vec<Updated>,
    layered: Vec<Layered>,
}

struct Worker {
    send: mpsc::Sender<Scan>,
    results: Mutex<mpsc::Receiver<Batch>>,
}

#[derive(Default)]
pub(crate) struct FocusReload {
    worker: OnceLock<Result<Worker, String>>,
    focused: AtomicBool,
    /// File ▸ Scan for Changed Footage was chosen: scan at the next frame.
    requested: AtomicBool,
    /// Items to look at once, from the next frame on ([`check_opened`]).
    opened: Mutex<Vec<PrimPath>>,
    /// Items to read again, from the next frame on ([`read_again`]).
    again: Mutex<Vec<PrimPath>>,
    saved: super::saved::Saved,
}

impl FocusReload {
    fn worker(&self) -> Result<&Worker, &String> {
        self.worker
            .get_or_init(|| {
                let (send, scans) = mpsc::channel::<Scan>();
                let (complete, results) = mpsc::channel();
                std::thread::Builder::new()
                    .name("bae-focus-footage".into())
                    .spawn(move || run(scans, complete))
                    .map_err(|e| e.to_string())?;
                Ok(Worker {
                    send,
                    results: Mutex::new(results),
                })
            })
            .as_ref()
    }
}

#[derive(PartialEq)]
struct SequenceStamp {
    first: PathBuf,
    members: Vec<(i64, u64, Option<SystemTime>)>,
}

impl SequenceStamp {
    /// The files of the sequence `path` is of; of a part of it only those.
    fn read(path: &Path, part: Option<(i64, i64)>) -> Option<Self> {
        let mut seq = bae_media::sequence::detect_sequence(path).ok()??;
        if let Some((first, last)) = part {
            seq = seq.within(first, last);
        }
        let first = seq.path_for(seq.frames[0]);
        let members = seq
            .frames
            .iter()
            .map(|n| {
                let info = std::fs::metadata(seq.path_for(*n)).ok()?;
                Some((*n, info.len(), info.modified().ok()))
            })
            .collect::<Option<_>>()?;
        Some(Self { first, members })
    }
}

/// By the file a sequence was imported from and the part of it.
type Stamps = HashMap<(String, Option<(i64, i64)>), Arc<SequenceStamp>>;

fn read_photoshop(path: &Path) -> Result<(Arc<PsdFile>, Document), String> {
    let file = bae_media::psd::prepare(path, true).map_err(|e| e.to_string())?;
    let mut document = bae_interop_psd::import::describe(&file).map_err(|e| e.to_string())?;
    document.before = bae_media::psd::before(path);
    Ok((file, document))
}

/// Where the files of a project are.
pub(crate) fn asset_files(project: Option<&Path>) -> bae_render::AssetFiles {
    let Some(path) = project else {
        return bae_render::AssetFiles::new(None);
    };
    bae_render::AssetFiles::for_location(path, vec![])
        .unwrap_or_else(|_| bae_render::AssetFiles::beside(path))
}

/// The file an item was imported from, not a copy of it in the project, if it is there.
pub(crate) fn located(assets: &bae_render::AssetFiles, file: &AssetFile) -> Option<PathBuf> {
    let mut location = assets.locator().locate_source(file);
    if location.is_missing() {
        location = assets.locator().locate(file);
    }
    location.path().map(Path::to_owned)
}

fn run(scans: mpsc::Receiver<Scan>, complete: mpsc::Sender<Batch>) {
    let mut sequences = Stamps::new();
    // Photoshop files that could not be read, as they were then: said once.
    let mut unreadable = HashMap::<PathBuf, (u64, Option<i64>)>::new();
    for scan in scans {
        let assets = asset_files(scan.project.as_deref());
        let mut next = Stamps::new();
        let mut files = Vec::new();
        let mut layered = Vec::<(PathBuf, AssetFile, Vec<Source>)>::new();
        // Illustrator and PDF files: read once for all their layers.
        let mut drawings = HashMap::<PathBuf, Probed>::new();
        for source in scan.sources {
            let linked = located(&assets, &source.file).or_else(|| {
                // If the old first frame disappeared, locate the surviving numbered frames.
                (source.sequence).then(|| PathBuf::from(&source.file.original))
            });
            let Some(linked) = &linked else { continue };
            let mut path = linked.as_path();
            let mut changed = false;
            if source.sequence {
                let original = &source.file.original;
                let stamp = match next.entry((original.clone(), source.part)) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        let stamp = if !scan.focused
                            && let Some(prev) = sequences.get(&(original.clone(), source.part))
                        {
                            prev.clone()
                        } else if let Some(stamp) = SequenceStamp::read(path, source.part) {
                            Arc::new(stamp)
                        } else {
                            continue;
                        };
                        e.insert(stamp)
                    }
                };
                changed = (sequences.get(&(original.clone(), source.part)))
                    .is_some_and(|old| old != stamp)
                    || Path::new(&source.file.original).file_name() != stamp.first.file_name();
                path = &stamp.first;
            }
            if !scan.focused {
                continue;
            }
            let Ok(current) = AssetFile::from_path(path, None, false) else {
                continue;
            };
            let photoshop = super::is_photoshop(path);
            if !scan.again
                && !changed
                && source.is_as_known(&current, photoshop)
                && !(scan.opened && (source.unplaced || another_size(path, source.size)))
            {
                continue;
            }
            if photoshop {
                match layered.iter_mut().find(|(p, ..)| p == path) {
                    Some((.., sources)) => sources.push(source),
                    None => layered.push((path.to_owned(), current, vec![source])),
                }
                continue;
            }
            let mut probed = Probed::default();
            if let Some(known) = drawings.get(path) {
                probed.files.clone_from(&known.files);
                probed.art_layers.clone_from(&known.art_layers);
                files.push(Updated { source, probed });
                continue;
            }
            super::probe_file(
                path,
                None,
                source.mode,
                &ImportDefaults {
                    sequence_range: source.part,
                    model_pictures: source.pictures.clone(),
                    ..scan.defaults.clone()
                },
                &mut HashSet::new(),
                &mut probed,
            );
            if super::is_vector(path) {
                drawings.insert(path.to_owned(), probed.clone());
            }
            files.push(Updated { source, probed });
        }
        sequences = next;
        let layered = layered.into_iter().filter_map(|(path, current, sources)| {
            let version = (current.size, current.mtime_ms);
            if !scan.forced && unreadable.get(&path) == Some(&version) {
                return None;
            }
            let read = read_photoshop(&path);
            if read.is_err() {
                unreadable.insert(path.clone(), version);
            } else {
                unreadable.remove(&path);
            }
            Some(Layered {
                path,
                sources,
                read,
            })
        });
        let batch = Batch {
            revision: scan.revision,
            forced: scan.forced,
            opened: scan.opened,
            layered: layered.collect(),
            files,
        };
        if !batch.files.is_empty() || !batch.layered.is_empty() {
            if complete.send(batch).is_err() {
                return;
            }
            scan.ctx.request_repaint();
        }
    }
}

impl bae_gpu::WarmUp for FocusReload {
    fn name(&self) -> &str {
        "footage focus watcher"
    }
    fn run(&self, _: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        self.worker().map(|_| ()).map_err(Clone::clone)
    }
}

/// Drops the shared decoder's frames of `path`. Renderers reopen only that file:
/// Reload Footage raises the item's file revision.
pub(super) fn invalidate(resources: &Resources, path: &str) {
    if let Some(library) = resources.get::<Arc<bae_media::MediaLibrary>>() {
        library.invalidate(Path::new(path));
    }
}

/// Whether the pictures of the file at `path` have another size than `known`,
/// from its header alone. Pictures turned by 90° are the same: AE and BAE can
/// follow the file's orientation differently.
fn another_size(path: &Path, known: Option<[u32; 2]>) -> bool {
    let read = || {
        if super::is_photoshop(path) || super::is_vector(path) {
            return None;
        }
        match super::formats().find(path) {
            Ok(format) if format.is_image() => {
                let source = format.open(path).ok()?;
                let video = source.info().video.as_ref()?;
                Some([video.width, video.height])
            }
            _ => bae_media::picture_size(path),
        }
    };
    match (known, known.and_then(|_| read())) {
        (Some([w, h]), Some(size)) => size != [w, h] && size != [h, w],
        _ => false,
    }
}

/// An After Effects project was opened: `items`, whose files may have changed
/// since it was saved ([`bae_interop_ae::ImportReport::changed_footage`]), are
/// looked at in the background, and read again when they have. AE does so once
/// its window is active; it is no undo step and leaves the project saved.
pub fn check_opened(resources: &Resources, items: Vec<PrimPath>) {
    if let Some(w) = resources.get::<Arc<FocusReload>>() {
        w.opened.lock().unwrap().extend(items);
    }
}

/// File ▸ Reload Footage: the Photoshop files `items` are layers of are read
/// again in the background, each once.
pub(super) fn read_again(resources: &Resources, items: Vec<PrimPath>) {
    if let Some(w) = resources.get::<Arc<FocusReload>>() {
        w.again.lock().unwrap().extend(items);
    }
}

/// File ▸ Scan for Changed Footage (Cmd/Ctrl+Alt+Shift+Q): every footage
/// item whose file changed on disk is read again at the next frame, whatever
/// Preferences ▸ Import says about reloading on focus.
pub(crate) fn scan_now(resources: &Resources) {
    if let Some(w) = resources.get::<Arc<FocusReload>>() {
        w.requested.store(true, Ordering::Relaxed);
    }
}

pub(crate) fn on_focus(ctx: &egui::Context, cx: &mut PanelContext<'_>) {
    let Some(w) = cx.resources.get::<Arc<FocusReload>>() else {
        return;
    };
    let forced = w.requested.swap(false, Ordering::Relaxed);
    let focused = ctx.input(|i| i.focused);
    let transition = w.focused.swap(focused, Ordering::Relaxed) != focused;
    let opened = std::mem::take(&mut *w.opened.lock().unwrap());
    let again = std::mem::take(&mut *w.again.lock().unwrap());
    let prefs = crate::prefs::current(cx.resources);
    let mode = prefs.str("import.auto_reload_mode");
    let all = mode == "all_footage_types";
    w.saved.follow(ctx, cx, mode != "off");
    let source = |item: PrimPath| Source::of(cx.stage, &item);
    #[derive(Clone, Copy, PartialEq)]
    enum Why {
        Opened,
        Again,
        Forced,
        Focus,
    }
    let send = |sources: Vec<Source>, focused: bool, why: Why| {
        if sources.is_empty() {
            return;
        }
        let Ok(worker) = w.worker() else { return };
        let revision = cx.stage.revision();
        let _ = cx.stage.changes_since(revision);
        let _ = worker.send.send(Scan {
            revision,
            sources,
            focused,
            forced: matches!(why, Why::Again | Why::Forced),
            opened: why == Why::Opened,
            again: why == Why::Again,
            project: cx
                .resources
                .get::<bae_ui::files::ProjectFile>()
                .and_then(|p| p.get()),
            defaults: ImportDefaults::of(&prefs),
            ctx: ctx.clone(),
        });
    };
    let opened = opened.into_iter().filter_map(source).collect();
    send(opened, true, Why::Opened);
    send(
        again.into_iter().filter_map(source).collect(),
        true,
        Why::Again,
    );
    if forced || transition && mode != "off" && (focused || all) {
        // A forced scan reads every file now, as on focus with all types.
        let (focused, all) = (focused || forced, all || forced);
        let sources = cx.stage.traverse().into_iter().filter_map(source);
        let wanted = |s: &Source| focused && !s.sequence || all;
        let why = if forced { Why::Forced } else { Why::Focus };
        send(sources.filter(wanted).collect(), focused, why);
    }
    let Some(Ok(worker)) = w.worker.get() else {
        return;
    };
    let batches: Vec<Batch> = worker.results.lock().unwrap().try_iter().collect();
    for batch in batches {
        let as_it_was = |source: &Source| {
            let wanted = batch.forced
                || batch.opened
                || mode != "off" && (!source.sequence || mode == "all_footage_types");
            let current = cx.stage.prim(&source.item);
            let current = current.and_then(|prim| AssetFile::from_prim(&prim));
            wanted && current.as_ref() == Some(&source.file)
        };
        if cx.stage.changes_since(batch.revision).is_none() {
            continue;
        }
        let mut layered = batch.layered;
        for file in &mut layered {
            file.sources.retain(as_it_was);
        }
        let mut files = batch.files;
        files.retain(|f| as_it_was(&f.source));
        let mut reloads = Vec::new();
        for mut result in files {
            if let Some(mut file) = result.probed.files.pop() {
                if let Some(view) = cx.stage.prim(&result.source.item) {
                    bae_import::stay_layer(&view, &mut file, &mut result.probed);
                }
                reloads.push(bae_motion::ReloadItem {
                    item: result.source.item,
                    file,
                });
            }
            super::verify::report(cx, bae_ui::tr("Reload Footage"), result.probed);
        }
        super::apply_reloads(cx, reloads, batch.opened);
        reload_photoshop(cx, layered, batch.opened);
    }
}

/// The items of each Photoshop file find their layers in it again, as one undo
/// step a file; `by_itself`: as none of the user's. What could not be read and
/// the layers that are gone are said together, once.
fn reload_photoshop(cx: &mut PanelContext<'_>, files: Vec<Layered>, by_itself: bool) {
    let (mut unread, mut gone) = (Vec::new(), Vec::new());
    for file in files {
        if file.sources.is_empty() {
            continue;
        }
        let (source, document) = match file.read {
            Ok(read) => read,
            Err(e) => {
                unread.push(format!("{}\n{e}", file.path.display()));
                continue;
            }
        };
        let mut layers = Vec::new();
        let items: Vec<_> = file.sources.iter().map(|s| s.item.clone()).collect();
        let in_place = bae_motion::photoshop::in_place(&document, cx.stage, &items);
        for item in &file.sources {
            let Some(view) = cx.stage.prim(&item.item) else {
                continue;
            };
            if bae_motion::photoshop::shown(&document, &view, in_place).is_none() {
                let name = view.value("psd:layer_name").and_then(|v| v.as_str());
                let name = name.unwrap_or(bae_ui::tr("Merged Layers")).to_owned();
                if !layers.contains(&name) {
                    layers.push(name);
                }
            }
        }
        if !layers.is_empty() {
            let file = super::file_name(&file.path);
            gone.push(format!("{file}\n• {}", layers.join("\n• ")));
        }
        invalidate(cx.resources, &file.path.to_string_lossy());
        bae_media::psd::keep_for_open(source);
        let mut params =
            serde_json::json!({ "file": file.path, "document": document, "items": items });
        if by_itself {
            params[bae_model::BY_ITSELF] = true.into();
        }
        cx.invoke_with("item.reload_photoshop", params);
    }
    if !gone.is_empty() {
        gone.insert(0, bae_ui::tr(GONE).to_owned());
    }
    unread.extend(gone);
    if !unread.is_empty() {
        crate::dialogs::alert(cx, bae_ui::tr("Reload Footage"), unread.join("\n\n"));
    }
}

/// Said above the Photoshop files and the layers they no longer have.
pub(super) const GONE: &str = "These layers are no longer in the Photoshop file. The footage that shows them is missing until the file has them again.";

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Value};
    use serde_json::json;

    /// A picture 1 × 1.
    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255; 4]).unwrap();
        drop(writer);
        out
    }

    /// The footage of an After Effects project just opened: a file of another
    /// length or, where the project recorded none, with pictures of another
    /// size is read again, by itself; one that is as it was is left alone.
    #[test]
    fn changed_footage_of_an_opened_project_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("picture.png");
        std::fs::write(&file, png()).unwrap();
        for (size, recorded, read) in [
            ([300, 200], Some(5), true),
            ([300, 200], None, true),
            ([1, 1], None, false),
        ] {
            let mut reg = CommandRegistry::with_builtins();
            bae_motion::register_commands(&mut reg);
            let author = AuthorId::new("user:test").unwrap();
            let mut stage = Stage::new();
            let run = |stage: &mut Stage, id: &str, params| {
                reg.execute(stage, &author, id, params).unwrap().output
            };
            let [w, h] = size.map(Value::Int);
            let kind = Value::Enum("footage".into());
            let attrs = json!({"width": w, "height": h, "kind": kind});
            let files = json!({"files": [{"path": file, "attrs": attrs}]});
            let item = run(&mut stage, "item.import", files)["items"][0].clone();
            let comp = json!({"width": 640, "height": 360, "fps": 25});
            let comp = run(&mut stage, "comp.create", comp)["path"].clone();
            let layer = json!({"comp": comp, "kind": "footage", "source": item});
            let layer = run(&mut stage, "layer.create", layer)["path"].clone();
            if let Some(length) = recorded {
                let length =
                    json!({"path": item, "attr": "file:size", "value": Value::Int(length)});
                run(&mut stage, "attr.set", length);
            }
            let steps = stage.undo_label(&author).map(str::to_owned);
            let mut resources = Resources::new();
            resources.insert(Arc::new(FocusReload::default()));
            let path = |v: &serde_json::Value| PrimPath::new(v.as_str().unwrap()).unwrap();
            check_opened(&resources, vec![path(&item)]);
            let ctx = egui::Context::default();
            let id = bae_ui::PanelId::new("test");
            let mut asked = Vec::new();
            for _ in 0..100 {
                let mut requests = bae_ui::PanelRequests::default();
                let mut cx =
                    PanelContext::new(&id, "test", &stage, &author, &resources, &mut requests);
                on_focus(&ctx, &mut cx);
                asked.extend(requests.invocations);
                if !asked.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(asked.len(), usize::from(read), "{size:?} {recorded:?}");
            let Some(asked) = asked.pop() else { continue };
            assert_eq!(asked.params[bae_model::BY_ITSELF], true);
            run(&mut stage, &asked.id, asked.params.clone());
            let anchor = stage.prim(&path(&layer)).unwrap();
            let anchor = anchor.value("transform:anchor_point").cloned();
            assert_eq!(anchor, Some(Value::Vec3([0.5, 0.5, 0.0])));
            // No step of the user's.
            assert_eq!(stage.undo_label(&author).map(str::to_owned), steps);
        }
    }

    /// The name a layer of [`psd`] gets, and Photoshop's id if it has one (`"b#7"`).
    fn name_and_id(name: &str) -> (&str, Option<u32>) {
        let name = name.split(' ').next().unwrap();
        name.split_once('#')
            .map_or((name, None), |(name, id)| (name, Some(id.parse().unwrap())))
    }

    /// A Photoshop file 8 × 6 with a layer for each of `names`: 2 × 1, or as wide
    /// as its name says (`"b 5"`).
    fn psd(names: &[&str]) -> Vec<u8> {
        fn long(out: &mut Vec<u8>, bytes: &[u8]) {
            out.extend((bytes.len() as u32).to_be_bytes());
            out.extend(bytes);
        }
        let (mut records, mut pixels) = (Vec::new(), Vec::new());
        for name in names {
            let width = name.split_once(' ').map_or(2, |(_, w)| w.parse().unwrap());
            for edge in [0, 0, 1, width] {
                records.extend(i32::to_be_bytes(edge));
            }
            records.extend(4u16.to_be_bytes());
            for channel in [-1i16, 0, 1, 2] {
                records.extend(channel.to_be_bytes());
                records.extend((2 + width as u32).to_be_bytes());
                pixels.extend([0, 0]);
                pixels.extend(vec![255; width as usize]);
            }
            records.extend(b"8BIMnorm\xff\0\0\0");
            let (name, id) = name_and_id(name);
            let name = name.as_bytes();
            let mut extra = vec![0; 8];
            extra.push(name.len() as u8);
            extra.extend(name);
            extra.resize(extra.len().next_multiple_of(4), 0);
            if let Some(id) = id {
                extra.extend(b"8BIMlyid");
                long(&mut extra, &id.to_be_bytes());
            }
            long(&mut records, &extra);
        }
        let mut layers = (names.len() as u16).to_be_bytes().to_vec();
        layers.extend(records);
        layers.extend(pixels);
        layers.resize(layers.len().next_multiple_of(2), 0);
        let mut section = Vec::new();
        long(&mut section, &layers);
        section.extend([0; 4]);
        let mut out = b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x06\0\0\0\x08\0\x08\0\x03".to_vec();
        out.extend([0; 8]);
        long(&mut out, &section);
        out.extend([0; 2 + 8 * 6 * 3]);
        out
    }

    /// A project with a layered Photoshop file, as an .aep brings it (issue 2191): each
    /// layer twice, known by its place, the file's size unknown.
    struct Layers {
        file: PathBuf,
        reg: CommandRegistry,
        author: AuthorId,
        stage: Stage,
        resources: Resources,
        items: Vec<PrimPath>,
        _dir: tempfile::TempDir,
    }

    impl Layers {
        fn new(names: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("art.psd");
            std::fs::write(&file, psd(names)).unwrap();
            let mut reg = CommandRegistry::with_builtins();
            bae_motion::register_commands(&mut reg);
            let author = AuthorId::new("user:test").unwrap();
            let mut stage = Stage::new();
            let mut items = Vec::new();
            for canvas in [false, true] {
                for (i, name) in names.iter().enumerate() {
                    let (name, _) = name_and_id(name);
                    let attrs = json!({
                        "width": Value::Int(2), "height": Value::Int(1),
                        "psd:layer": Value::Int(!(i as i64)), "psd:canvas": Value::Bool(canvas),
                        "psd:layer_name": Value::String(name.into()),
                    });
                    let files = json!({"files": [{"path": file, "name": name, "attrs": attrs}]});
                    let out = reg
                        .execute(&mut stage, &author, "item.import", files)
                        .unwrap();
                    items.push(PrimPath::new(out.output["items"][0].as_str().unwrap()).unwrap());
                }
            }
            let mut resources = Resources::new();
            resources.insert(Arc::new(FocusReload::default()));
            Layers {
                file,
                reg,
                author,
                stage,
                resources,
                items,
                _dir: dir,
            }
        }

        /// The file is written again, at another time than before.
        fn change(&self, bytes: &[u8]) {
            std::fs::write(&self.file, bytes).unwrap();
            let file = std::fs::File::options().write(true).open(&self.file);
            let later = std::time::Duration::from_secs(60 + bytes.len() as u64);
            let file = file.unwrap();
            let time = file.metadata().unwrap().modified().unwrap() + later;
            file.set_modified(time).unwrap();
        }

        /// What BAE runs once it looked at the files, which it then does.
        fn look(&mut self) -> Vec<(String, serde_json::Value)> {
            let ctx = egui::Context::default();
            let id = bae_ui::PanelId::new("test");
            let mut asked = Vec::new();
            for _ in 0..60 {
                let mut requests = bae_ui::PanelRequests::default();
                let mut cx = PanelContext::new(
                    &id,
                    "test",
                    &self.stage,
                    &self.author,
                    &self.resources,
                    &mut requests,
                );
                on_focus(&ctx, &mut cx);
                for i in requests.invocations {
                    asked.push((i.id.clone(), i.params.clone()));
                    (self
                        .reg
                        .execute(&mut self.stage, &self.author, &i.id, i.params))
                    .unwrap();
                }
                if !asked.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            asked
        }

        /// The alert up now, which is closed.
        fn alert(&self) -> Option<String> {
            let dialogs = crate::dialogs::shared(&self.resources);
            let mut d = dialogs.lock();
            match d.open.take() {
                Some(crate::dialogs::Dialog::Alert { message, .. }) => Some(message),
                _ => None,
            }
        }

        fn value(&self, item: usize, attr: &str) -> Option<Value> {
            (self.stage.prim(&self.items[item]).unwrap().value(attr)).cloned()
        }
    }

    /// Issue 2191: a Photoshop file as it was is left alone, whatever size the
    /// project has for it. One that changed is read once for all its layers, which
    /// find their place in it again.
    #[test]
    fn a_photoshop_file_is_read_again_once_when_it_changed() {
        let mut p = Layers::new(&["a", "b", "c"]);
        // As BAE 0.2.4 left it: the size of the layer's picture.
        for item in p.items.clone() {
            let size = json!({"path": item, "attr": "file:size", "value": Value::Int(8)});
            p.reg
                .execute(&mut p.stage, &p.author, "attr.set", size)
                .unwrap();
        }
        scan_now(&p.resources);
        assert_eq!(p.look(), []);
        check_opened(&p.resources, p.items.clone());
        assert_eq!(p.look(), []);

        p.change(&psd(&["c", "a", "b 5"]));
        let steps = p.stage.undo_label(&p.author).map(str::to_owned);
        check_opened(&p.resources, p.items.clone());
        let asked = p.look();
        let ids: Vec<_> = asked.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["item.reload_photoshop"]);
        assert_eq!(asked[0].1["items"], json!(p.items));
        // Opening is no step of the user's.
        assert_eq!(p.stage.undo_label(&p.author).map(str::to_owned), steps);
        assert_eq!(p.alert(), None);
        let place = |i: i64| Some(Value::Int(!i));
        let places = |p: &Layers| [0, 1, 2].map(|i| p.value(i, "psd:layer"));
        assert_eq!(places(&p), [place(1), place(2), place(0)]);
        let widths = [1, 4].map(|b| p.value(b, "width"));
        assert_eq!(widths, [5, 8].map(|w| Some(Value::Int(w))));
        // An AE project has the layers' styles and masks on the layers showing them.
        assert_eq!(p.value(0, "psd:ignore_styles"), None);
        scan_now(&p.resources);
        assert_eq!(p.look(), []);
    }

    /// Layers the file no longer has are said once, together, and are left
    /// alone until the file changes again.
    #[test]
    fn photoshop_layers_that_are_gone_are_said_once() {
        let mut p = Layers::new(&["a", "b", "c"]);
        p.change(&psd(&["b"]));
        scan_now(&p.resources);
        assert_eq!(p.look().len(), 1);
        let said = p.alert().unwrap();
        assert!(said.ends_with("art.psd\n• a\n• c"), "{said}");
        assert_eq!(p.alert(), None);
        // Not the layer that is now where "a" was.
        assert_eq!(p.value(0, "psd:layer"), Some(Value::Int(!9999)));
        scan_now(&p.resources);
        assert_eq!(p.look(), []);
        // One undo step for the file; a layer that is back is found.
        p.stage.undo(&p.author).unwrap();
        assert_eq!(p.value(0, "psd:layer"), Some(Value::Int(!0)));
        p.stage.redo(&p.author).unwrap();
        p.change(&psd(&["b", "c", "a"]));
        read_again(&p.resources, p.items.clone());
        assert_eq!(p.look().len(), 1);
        assert_eq!(p.alert(), None);
        assert_eq!(p.value(0, "psd:layer"), Some(Value::Int(!2)));
    }

    /// Layers of one name in a file from an AE project, which has only their places: each is
    /// the one it was once the file has another time (a copy has), another order, or one of
    /// them no more.
    #[test]
    fn layers_of_one_name_are_told_apart() {
        let place = |i: i64| Some(Value::Int(!i));
        let id = |i: i64| Some(Value::Int(i));
        let places = |p: &Layers| [0, 1, 2, 3].map(|i| p.value(i, "psd:layer"));
        // Without ids, too.
        let all = ["same", "same", "b", "same"];
        let mut p = Layers::new(&all);
        p.change(&psd(&all));
        scan_now(&p.resources);
        assert_eq!(p.look().len(), 1);
        assert_eq!((places(&p), p.alert()), ([0, 1, 2, 3].map(place), None));

        let all = ["same#11", "same#12", "b#13", "same#14"];
        let mut p = Layers::new(&all);
        p.change(&psd(&all));
        check_opened(&p.resources, p.items.clone());
        assert_eq!(p.look().len(), 1);
        assert_eq!((places(&p), p.alert()), ([11, 12, 13, 14].map(id), None));

        for (now, found) in [
            (
                vec!["same#14", "b#13", "same#11", "same#12"],
                [11, 12, 13, 14],
            ),
            (vec!["same#11", "b#13", "same#14"], [11, !9999, 13, 14]),
        ] {
            let mut p = Layers::new(&all);
            // Shown as it was before Photoshop saved it.
            bae_media::psd::prepare(&p.file, false).unwrap();
            p.change(&psd(&now));
            scan_now(&p.resources);
            assert_eq!(p.look().len(), 1);
            assert_eq!(places(&p), found.map(id), "{now:?}");
            assert_eq!(p.alert().is_some(), found.contains(&!9999));
        }
    }

    /// A file that is no Photoshop file any more (half written) is said once.
    #[test]
    fn a_photoshop_file_that_cannot_be_read_is_said_once() {
        let mut p = Layers::new(&["a", "b"]);
        p.change(&psd(&["a", "b"])[..40]);
        check_opened(&p.resources, p.items.clone());
        assert_eq!(p.look(), []);
        assert!(p.alert().unwrap().contains("art.psd"));
        check_opened(&p.resources, p.items.clone());
        assert_eq!(p.look(), []);
        assert_eq!(p.alert(), None);
    }

    /// Painted on while BAE was not running, which never saw the file as it was: a layer that is
    /// larger than it was is still the one at its place.
    #[test]
    fn a_layer_painted_on_while_bae_was_closed_is_still_that_one() {
        for all in [
            vec!["arm#11", "arm#12"],
            vec!["arm#11", "arm#12", "arm#13"],
            vec!["arm", "arm"],
        ] {
            for painted in 0..all.len() {
                let mut p = Layers::new(&all);
                let mut now: Vec<String> = all.iter().map(|name| (*name).to_owned()).collect();
                now[painted] += " 5";
                let now: Vec<&str> = now.iter().map(String::as_str).collect();
                p.change(&psd(&now));
                check_opened(&p.resources, p.items.clone());
                assert_eq!(p.look().len(), 1, "{now:?}");
                let layers: Vec<_> = (0..all.len()).map(|i| p.value(i, "psd:layer")).collect();
                let own = |(i, name): (usize, &&str)| {
                    let (_, id) = name_and_id(name);
                    Some(Value::Int(id.map_or(!(i as i64), i64::from)))
                };
                let own: Vec<_> = all.iter().enumerate().map(own).collect();
                assert_eq!(layers, own, "{now:?}");
                assert_eq!(p.alert(), None);
            }
        }
    }

    /// Of two layers of one name one is deleted: it is gone, and not the other one. Known by
    /// their places (from an AE project) and by their ids.
    #[test]
    fn of_two_of_a_name_the_deleted_one_is_gone() {
        for by_id in [false, true] {
            for (deleted, left) in [(0, "arm#12"), (1, "arm#11")] {
                let mut p = Layers::new(&["arm#11", "arm#12", "b#13"]);
                if by_id {
                    for (i, id) in [11, 12, 13, 11, 12, 13].into_iter().enumerate() {
                        let set = json!({"path": p.items[i], "attr": "psd:layer", "value": Value::Int(id)});
                        p.reg
                            .execute(&mut p.stage, &p.author, "attr.set", set)
                            .unwrap();
                    }
                }
                bae_media::psd::prepare(&p.file, false).unwrap();
                p.change(&psd(&[left, "b#13"]));
                scan_now(&p.resources);
                assert_eq!(p.look().len(), 1);
                let layers = [0, 1, 2].map(|i| p.value(i, "psd:layer"));
                let mut own = [11, 12, 13];
                // (An id is of no other layer: it stays, and nothing is found by it.)
                if !by_id {
                    own[deleted] = !9999;
                }
                assert_eq!(layers, own.map(|id| Some(Value::Int(id))), "{by_id} {left}");
                assert!(p.alert().is_some());
            }
        }
    }
}

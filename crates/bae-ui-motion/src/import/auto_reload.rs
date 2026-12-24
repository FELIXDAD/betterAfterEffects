//! Scan linked footage when the application regains focus, and on File ▸
//! Scan for Changed Footage. All filesystem work runs on one worker.
use super::{ImportDefaults, Probed};
use bae_app::Resources;
use bae_model::{AssetFile, PrimPath};
use bae_ui::PanelContext;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::SystemTime;

struct Source {
    item: PrimPath,
    file: AssetFile,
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
    ctx: egui::Context,
}

struct Updated {
    source: Source,
    revision: u64,
    probed: Probed,
    forced: bool,
    opened: bool,
}

struct Worker {
    send: mpsc::Sender<Scan>,
    /// The changed files of one scan (reloaded as one undo step).
    results: Mutex<mpsc::Receiver<Vec<Updated>>>,
}

#[derive(Default)]
pub(super) struct FocusReload {
    worker: OnceLock<Result<Worker, String>>,
    focused: AtomicBool,
    /// File ▸ Scan for Changed Footage was chosen: scan at the next frame.
    requested: AtomicBool,
    /// Items to look at once, from the next frame on ([`check_opened`]).
    opened: Mutex<Vec<PrimPath>>,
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

fn run(scans: mpsc::Receiver<Scan>, complete: mpsc::Sender<Vec<Updated>>) {
    let mut sequences = Stamps::new();
    for scan in scans {
        let assets = match &scan.project {
            Some(path) => match bae_render::AssetFiles::for_location(path, vec![]) {
                Ok(assets) => assets,
                Err(_) => bae_render::AssetFiles::beside(path),
            },
            None => bae_render::AssetFiles::new(None),
        };
        let mut next = Stamps::new();
        let mut updated = Vec::new();
        for source in scan.sources {
            // The file it was imported from, not a copy of it in the project.
            let mut location = assets.locator().locate_source(&source.file);
            if location.is_missing() {
                location = assets.locator().locate(&source.file);
            }
            let linked = location.path().or_else(|| {
                // If the old first frame disappeared, locate the surviving numbered frames.
                (source.sequence && location.is_missing()).then(|| Path::new(&source.file.original))
            });
            let Some(mut path) = linked else { continue };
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
            if !changed
                && current.size == source.file.size
                && current.mtime_ms == source.file.mtime_ms
                && !(scan.opened && (source.unplaced || another_size(path, source.size)))
            {
                continue;
            }
            let mut probed = Probed::default();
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
            updated.push(Updated {
                source,
                revision: scan.revision,
                probed,
                forced: scan.forced,
                opened: scan.opened,
            });
        }
        sequences = next;
        if !updated.is_empty() {
            if complete.send(updated).is_err() {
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
    let prefs = crate::prefs::current(cx.resources);
    let mode = prefs.str("import.auto_reload_mode");
    let all = mode == "all_footage_types";
    let source = |item: PrimPath| {
        let prim = cx.stage.prim(&item)?;
        if !prim.is_a(&bae_model::PrimType::ASSET) {
            return None;
        }
        let pixels = |attr: &str| match prim.value(attr) {
            Some(bae_model::Value::Int(v)) => u32::try_from(*v).ok(),
            _ => None,
        };
        Some(Source {
            file: AssetFile::from_prim(&prim)?,
            mode: super::sequence_mode(&prim),
            sequence: prim.value("kind").and_then(bae_model::Value::as_str) == Some("sequence"),
            part: bae_model::asset::sequence_part(&prim),
            pictures: crate::model_layers::pictures(&prim),
            size: pixels("width").zip(pixels("height")).map(|(w, h)| [w, h]),
            unplaced: prim.value("model:anchor").is_none()
                && bae_render::model::TopNode::of(&prim) == bae_render::model::TopNode::InLayer,
            item,
        })
    };
    let send = |sources: Vec<Source>, focused: bool, forced: bool, opened: bool| {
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
            forced,
            opened,
            project: cx
                .resources
                .get::<bae_ui::files::ProjectFile>()
                .and_then(|p| p.get()),
            defaults: ImportDefaults::of(&prefs),
            ctx: ctx.clone(),
        });
    };
    if !opened.is_empty() {
        // Layered Photoshop files are rebuilt as a step of the user's.
        let whole = |s: &Source| !super::is_photoshop(Path::new(&s.file.original));
        let sources = opened.into_iter().filter_map(source).filter(whole);
        send(sources.collect(), true, false, true);
    }
    if forced || transition && mode != "off" && (focused || all) {
        // A forced scan reads every file now, as on focus with all types.
        let (focused, all) = (focused || forced, all || forced);
        let sources = cx.stage.traverse().into_iter().filter_map(source);
        let wanted = |s: &Source| focused && !s.sequence || all;
        send(sources.filter(wanted).collect(), focused, forced, false);
    }
    if let Some(Ok(worker)) = w.worker.get() {
        let batches: Vec<_> = worker.results.lock().unwrap().try_iter().collect();
        let (mut reloads, mut opened) = (Vec::new(), Vec::new());
        for mut result in batches.into_iter().flatten() {
            let wanted = result.forced
                || result.opened
                || mode != "off" && (!result.source.sequence || mode == "all_footage_types");
            if !wanted || cx.stage.changes_since(result.revision).is_none() {
                continue;
            }
            let current = cx
                .stage
                .prim(&result.source.item)
                .and_then(|prim| AssetFile::from_prim(&prim));
            if current.as_ref() != Some(&result.source.file) {
                continue;
            }
            if let Some((path, _)) = result.probed.photoshop.pop() {
                // A changed layered PSD goes through the Photoshop import, as
                // File > Reload Footage does (its layers are rebuilt).
                let defaults = ImportDefaults::of(&prefs);
                super::queue_psd_replace(cx, &path, &result.source.item, &defaults, true);
            } else if let Some(file) = result.probed.files.pop() {
                let list = if result.opened {
                    &mut opened
                } else {
                    &mut reloads
                };
                list.push(bae_motion::ReloadItem {
                    item: result.source.item,
                    file,
                });
            }
            super::verify::report(cx, bae_ui::tr("Reload Footage"), result.probed);
        }
        super::apply_reloads(cx, reloads, false);
        super::apply_reloads(cx, opened, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Stage, Value};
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
}

//! Footage AE shows as missing: its file is not found, or BAE cannot read
//! it (the decoder failed to open it). The Project panel and the Timeline
//! draw these items with AE's colour-bars icon; the renderer draws colour
//! bars for them. Checked off the UI thread (looking files up can take long
//! on network drives) when the project changes and every few seconds.

use bae_app::Resources;
use bae_model::ColdSort as _;
use bae_model::asset::FolderLook;
use bae_model::{AssetFile, PrimPath, PrimType, Stage};
use bae_render::FileStamps;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Why an item cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// The file is not found.
    Missing,
    /// The file is there, but cannot be read (the decoder's message).
    Unreadable(String),
}

impl Unavailable {
    /// The hover text.
    pub fn describe(&self) -> String {
        match self {
            Self::Missing => {
                bae_ui::tr("The file is missing. Colour bars are shown instead.").to_owned()
            }
            Self::Unreadable(why) => format!(
                "{} {}",
                bae_ui::tr("BAE cannot read this file. Colour bars are shown instead."),
                bae_ui::tr(why)
            ),
        }
    }
}

pub type Items = Arc<HashMap<PrimPath, Unavailable>>;

/// The files of the footage for who has no [`egui::Context`] at hand (the
/// sound of the previews): what [`FootageStatus`] found last.
#[derive(Default)]
pub struct Found(Mutex<Arc<Snapshot>>);

/// What [`Found`] has.
pub fn found(resources: &Resources) -> Arc<Snapshot> {
    match resources.get::<Arc<Found>>() {
        Some(found) => found.0.lock().unwrap().clone(),
        None => Arc::default(),
    }
}

/// A complete, immutable view for all the consumers of one preview scene.
/// Paths, including those of proxies, and their disk-cache stamps are published together.
#[derive(Default)]
pub struct Snapshot {
    pub files: Arc<HashMap<PrimPath, PathBuf>>,
    pub stamps: Arc<FileStamps>,
    pub generation: u64,
    items: Items,
}

impl Snapshot {
    /// Where the file of a footage item is.
    pub fn file(&self, asset: &bae_model::PrimView<'_>) -> Option<PathBuf> {
        self.files.get(asset.path()).cloned()
    }

    /// Whether the file of `item` was not found.
    pub fn is_missing(&self, item: &PrimPath) -> bool {
        self.items.get(item) == Some(&Unavailable::Missing)
    }

    /// The graph can be gone by the time a change is spotted. Its shared
    /// decoder survives, including a failed open or a cached sequence member.
    fn invalidate_changes(&self, next: &Self, library: &bae_media::MediaLibrary) {
        for (path, old) in &*self.stamps {
            if next.stamps.get(path) != Some(old) {
                library.invalidate(path);
            }
        }
        if !self.stamps.is_empty() {
            for path in next.stamps.keys() {
                if !self.stamps.contains_key(path) {
                    library.invalidate(path);
                }
            }
        }
    }

    /// The items whose file was not found, in the project's order. (A
    /// placeholder never had one.)
    pub fn missing(&self, stage: &Stage) -> Vec<PrimPath> {
        let items = stage.prims_of(&PrimType::ASSET);
        let had = |item: &PrimPath| AssetFile::from_prim(&stage.prim(item)?);
        let missing = |item: &PrimPath| {
            self.items.get(item) == Some(&Unavailable::Missing) && had(item).is_some()
        };
        items.iter().filter(|i| missing(i)).cloned().collect()
    }
}

const RECHECK: Duration = Duration::from_secs(4);

/// How often the folder of a project on a network drive is asked whether
/// something changed in it, for footage that is not where the project says.
const RECHECK_SHARE: Duration = Duration::from_secs(30);

#[derive(Default, PartialEq, Eq)]
struct Inputs {
    project: Option<PathBuf>,
    files: Vec<(PrimPath, Option<AssetFile>)>,
    /// Whether each sequence uses alphabetical ordering.
    sequences: HashMap<PrimPath, bool>,
    /// The layer of its Photoshop file each item is that is one alone.
    layers: HashMap<PrimPath, bae_model::psd::LayerKey>,
}

#[derive(Default)]
struct State {
    revision: Option<u64>,
    /// The project's footage items `inputs` are of.
    items: Arc<[PrimPath]>,
    inputs: Arc<Inputs>,
    checked: Option<Instant>,
    running: bool,
    snapshot: Arc<Snapshot>,
    /// What the folder of the project has of the footage that is not where
    /// the project says. The worker's.
    look: Arc<Mutex<FolderLook>>,
}

#[derive(Clone, Default)]
pub struct FootageStatus {
    state: Arc<Mutex<State>>,
}

impl FootageStatus {
    /// Project, Timeline and viewers of one window use one scan.
    pub fn shared(ctx: &egui::Context) -> Self {
        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<Self>(egui::Id::new("footage status"))
                .clone()
        })
    }

    pub fn items(&self, stage: &Stage, resources: &Resources, ctx: &egui::Context) -> Items {
        self.snapshot(stage, resources, ctx)
            .map_or_else(Items::default, |s| s.items.clone())
    }

    /// The files are looked at again at the next chance: one was saved.
    pub fn look_soon(&self) {
        let mut state = self.state.lock().unwrap();
        // (Never as if it had not looked yet: a viewer would wait for it.)
        if let Some(at) = state.checked {
            state.checked = at.checked_sub(RECHECK).or(Some(at));
        }
    }

    /// What was found last.
    pub fn latest(&self) -> Arc<Snapshot> {
        self.state.lock().unwrap().snapshot.clone()
    }

    /// A new set of references needs its first scan before the viewer can
    /// request frames. Periodic scans keep serving the previous snapshot.
    pub fn snapshot(
        &self,
        stage: &Stage,
        resources: &Resources,
        ctx: &egui::Context,
    ) -> Option<Arc<Snapshot>> {
        let snapshot = self.scan(stage, resources, ctx);
        if let (Some(snapshot), Some(found)) = (&snapshot, resources.get::<Arc<Found>>()) {
            let mut found = found.0.lock().unwrap();
            if !Arc::ptr_eq(&found, snapshot) {
                found.clone_from(snapshot);
            }
        }
        snapshot
    }

    fn scan(
        &self,
        stage: &Stage,
        resources: &Resources,
        ctx: &egui::Context,
    ) -> Option<Arc<Snapshot>> {
        let mut state = self.state.lock().unwrap();
        let project = resources
            .get::<bae_ui::files::ProjectFile>()
            .and_then(|p| p.get());
        let changed = |r| r != stage.revision() && footage_changed(stage, r, &state.items);
        if state.inputs.project != project || state.revision.is_none_or(changed) {
            state.items = stage.prims_of(&PrimType::ASSET);
            let inputs = Inputs::new(project, stage, &state.items);
            if *state.inputs != inputs {
                state.inputs = Arc::new(inputs);
                state.checked = None;
            }
        }
        state.revision = Some(stage.revision());
        // Dropping the last reference still needs a worker to retire the old decoders.
        if state.inputs.files.is_empty() && state.snapshot.stamps.is_empty() {
            if state.checked.is_none() {
                state.snapshot = Arc::new(Snapshot {
                    generation: state.snapshot.generation + 1,
                    ..Snapshot::default()
                });
                state.checked = Some(Instant::now());
            }
            return Some(state.snapshot.clone());
        }
        if !state.running && state.checked.is_none_or(|at| at.elapsed() >= RECHECK) {
            state.running = true;
            let inputs = state.inputs.clone();
            let previous = state.snapshot.clone();
            let library = crate::media_library::shared(resources);
            let look = state.look.clone();
            let shared = self.state.clone();
            let repaint = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("bae-footage-status".into())
                .spawn(move || {
                    let mut next = check(&inputs, library.as_deref(), &mut look.lock().unwrap());
                    let changed = previous.files != next.files || previous.stamps != next.stamps;
                    next.generation = previous.generation + u64::from(changed);
                    if changed && let Some(library) = library {
                        previous.invalidate_changes(&next, &library);
                    }
                    let mut state = shared.lock().unwrap();
                    state.running = false;
                    let stale = !Arc::ptr_eq(&inputs, &state.inputs);
                    let redraw =
                        stale || changed || state.checked.is_none() || previous.items != next.items;
                    if !stale {
                        state.snapshot = Arc::new(next);
                        state.checked = Some(Instant::now());
                    }
                    drop(state);
                    if redraw {
                        repaint.request_repaint();
                    }
                    repaint.request_repaint_after(RECHECK);
                });
            if let Err(e) = spawned {
                tracing::warn!("footage status: {e}");
                state.running = false;
                ctx.request_repaint_after(RECHECK);
            }
        }
        if let Some(at) = state.checked
            && !state.running
        {
            ctx.request_repaint_after(RECHECK.saturating_sub(at.elapsed()));
        }
        state.checked.map(|_| state.snapshot.clone())
    }
}

/// Whether the edits since `revision`, when there were these `items`, may have
/// changed which footage items there are or where their files are: not those of
/// other prims. (Nor is a history that no longer reaches back that far enough.)
pub fn footage_changed(stage: &Stage, revision: u64, items: &Arc<[PrimPath]>) -> bool {
    !Arc::ptr_eq(items, &stage.prims_of(&PrimType::ASSET))
        || !stage.holds_since(revision, |change| {
            matches!(change, bae_model::Change::AttrChanged { path, .. }
                if stage.prim(path).is_none_or(|prim| prim.is_a(&PrimType::ASSET)))
        })
}

impl Inputs {
    fn new(project: Option<PathBuf>, stage: &Stage, items: &[PrimPath]) -> Self {
        let mut inputs = Self {
            project,
            ..Self::default()
        };
        for item in items {
            let Some(prim) = stage.prim(item) else {
                continue;
            };
            let kind = prim.value("kind").and_then(bae_model::Value::as_str);
            let file = AssetFile::from_prim(&prim);
            if file.is_none() && matches!(kind, Some("solid" | "audio" | "vector" | "model")) {
                continue;
            }
            if kind == Some("sequence") {
                let alphabetical = prim
                    .value("sequence:pattern")
                    .and_then(bae_model::Value::as_str)
                    .is_some_and(|n| n.starts_with("*."));
                inputs.sequences.insert(item.clone(), alphabetical);
            }
            if let Some(layer) = bae_model::psd::LayerImage::from_asset(&prim) {
                inputs.layers.insert(item.clone(), layer.key);
            }
            inputs.files.push((item.clone(), file));
        }
        inputs
    }
}

/// Resolve different links concurrently, without queuing a thread per layer.
/// All filesystem access, including opening a package, stays on the workers.
/// What is not where the project says is looked for in its folder, once for
/// all of it.
fn check(
    inputs: &Inputs,
    library: Option<&bae_media::MediaLibrary>,
    look: &mut FolderLook,
) -> Snapshot {
    let assets = match &inputs.project {
        Some(path) => match bae_render::AssetFiles::for_location(path, vec![]) {
            Ok(assets) => assets,
            Err(e) => {
                tracing::warn!("footage status: {e}");
                bae_render::AssetFiles::beside(path)
            }
        },
        None => bae_render::AssetFiles::new(None),
    };
    let pending = Mutex::new(inputs.files.iter());
    let elsewhere = Mutex::new(Vec::new());
    let scanned = Mutex::new(std::collections::HashSet::new());
    let note = |scan: &mut Scan, item: &PrimPath, path: PathBuf| {
        let Ok(info) = std::fs::metadata(&path) else {
            scan.items.insert(item.clone(), Unavailable::Missing);
            return;
        };
        let layer = inputs.layers.get(item).copied();
        if let Some(why) = library.and_then(|l| l.open_error(&path, layer)) {
            let unreadable = Unavailable::Unreadable(why);
            scan.items.insert(item.clone(), unreadable);
        }
        if let Some(&alphabetical) = inputs.sequences.get(item)
            && scanned.lock().unwrap().insert((path.clone(), alphabetical))
        {
            sequence_stamps(&path, alphabetical, &mut scan.stamps);
        }
        let stamp = (info.len(), info.modified().ok());
        scan.stamps.insert(path.clone(), stamp);
        scan.files.insert(item.clone(), path);
    };
    let scan = || {
        let mut scan = Scan::default();
        loop {
            let Some((item, file)) = pending.lock().unwrap().next() else {
                break;
            };
            let Some(file) = file else {
                scan.items.insert(item.clone(), Unavailable::Missing);
                continue;
            };
            match assets.resolve_recorded(file) {
                Ok(Some(path)) => note(&mut scan, item, path),
                Ok(None) => elsewhere.lock().unwrap().push((item.clone(), file.clone())),
                Err(_) => {
                    scan.items.insert(item.clone(), Unavailable::Missing);
                }
            }
        }
        scan
    };
    // Package extraction can write the same entry for two references.
    let workers = if assets.locator().package().is_some() {
        1
    } else {
        inputs.files.len().min(4)
    };
    let mut all = std::thread::scope(|scope| {
        let handles: Vec<_> = (1..workers)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .name("bae-footage-status".into())
                    .spawn_scoped(scope, scan)
                    .ok()
            })
            .collect();
        let mut all = scan();
        for h in handles {
            let other = h.join().unwrap();
            all.files.extend(other.files);
            all.items.extend(other.items);
            all.stamps.extend(other.stamps);
        }
        all
    });
    let mut elsewhere = elsewhere.into_inner().unwrap();
    elsewhere.cold_sort_by(|(a, _), (b, _)| a.cmp(b));
    let resolver = &assets.locator().resolver;
    let share = (resolver.base_dir.as_deref())
        .is_some_and(|dir| !elsewhere.is_empty() && bae_platform::disk::on_network_volume(dir));
    let pause = if share { RECHECK_SHARE } else { Duration::ZERO };
    let mut found = look.find(resolver, elsewhere.clone(), pause);
    for (item, _) in elsewhere {
        match found.remove(&item) {
            Some(path) => note(&mut all, &item, path),
            None => {
                all.items.insert(item, Unavailable::Missing);
            }
        }
    }
    Snapshot {
        files: Arc::new(all.files),
        items: Arc::new(all.items),
        stamps: Arc::new(all.stamps),
        generation: 0,
    }
}

/// What [`check`] found so far.
#[derive(Default)]
struct Scan {
    files: HashMap<PrimPath, PathBuf>,
    items: HashMap<PrimPath, Unavailable>,
    stamps: FileStamps,
}

/// Only members of this sequence affect its preview. On Windows the
/// directory entries already contain file sizes and modification times.
fn sequence_stamps(first: &std::path::Path, alphabetical: bool, stamps: &mut FileStamps) {
    use bae_media::sequence::{parse_numbered_name, same_sequence};
    let Some(dir) = first.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let reference = first
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(parse_numbered_name);
    for entry in entries.flatten() {
        let member = entry.path();
        let matches = if alphabetical {
            member
                .extension()
                .zip(first.extension())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        } else {
            member
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(parse_numbered_name)
                .zip(reference.as_ref())
                .is_some_and(|(n, r)| same_sequence(r, &n))
        };
        if matches
            && let Ok(info) = entry.metadata()
            && info.is_file()
        {
            stamps.insert(member, (info.len(), info.modified().ok()));
        }
    }
}

/// AE's icon of a missing item: colour bars over a grey ramp.
pub fn paint_icon(p: &egui::Painter, rect: egui::Rect) {
    use egui::{Color32, Rect, pos2};
    let r = Rect::from_center_size(rect.center(), egui::vec2(rect.width(), rect.height() * 0.8));
    let bars = [
        Color32::from_rgb(204, 204, 204),
        Color32::from_rgb(255, 255, 0),
        Color32::from_rgb(0, 255, 255),
        Color32::from_rgb(0, 255, 0),
        Color32::from_rgb(255, 0, 255),
        Color32::from_rgb(255, 0, 0),
        Color32::from_rgb(0, 0, 255),
    ];
    let bars_bottom = r.top() + r.height() * 0.62;
    let w = r.width() / bars.len() as f32;
    for (i, c) in bars.into_iter().enumerate() {
        let x = r.left() + w * i as f32;
        p.rect_filled(
            Rect::from_min_max(pos2(x, r.top()), pos2(x + w, bars_bottom)),
            0.0,
            c,
        );
    }
    // The ramp and the black step row under the bars.
    let ramp = Rect::from_min_max(pos2(r.left(), bars_bottom), pos2(r.right(), r.bottom()));
    let steps = 6;
    let sw = ramp.width() / steps as f32;
    for i in 0..steps {
        let v = 255 - (i * 255 / steps) as u8;
        p.rect_filled(
            Rect::from_min_max(
                pos2(ramp.left() + sw * i as f32, ramp.top()),
                pos2(ramp.left() + sw * (i + 1) as f32, ramp.center().y),
            ),
            0.0,
            Color32::from_gray(v),
        );
    }
    p.rect_filled(
        Rect::from_min_max(pos2(ramp.left(), ramp.center().y), ramp.max),
        0.0,
        Color32::from_gray(20),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_refresh_offline_files_and_sequence_members_without_blocking_the_viewer() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("frame01.png");
        let next = dir.path().join("frame02.png");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&next, b"next").unwrap();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let out = reg.execute(&mut stage, &author, "item.import", serde_json::json!({
            "files": [{"path": first, "attrs": {"kind": {"type":"enum","value":"sequence"}}}]
        })).unwrap().output;
        let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
        let ctx = egui::Context::default();
        let resources = Resources::new();
        let status = FootageStatus::shared(&ctx);
        let get = || status.snapshot(&stage, &resources, &ctx);
        let wait = || {
            let start = Instant::now();
            loop {
                if let Some(snapshot) = get()
                    && !status.state.lock().unwrap().running
                {
                    return snapshot;
                }
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let refresh = || {
            status.state.lock().unwrap().checked = Some(Instant::now() - RECHECK);
            let during = get().expect("previous snapshot remains available");
            (during, wait())
        };
        assert!(get().is_none());
        let snapshot = wait();
        let member = snapshot.files[&item].with_file_name("frame02.png");
        assert_eq!(snapshot.stamps[&member].0, 4);
        std::fs::write(dir.path().join("unrelated02.png"), b"other").unwrap();
        assert_eq!(refresh().1.generation, snapshot.generation);
        std::fs::write(&next, b"changed").unwrap();
        let (previous, changed) = refresh();
        assert_eq!(previous.generation, snapshot.generation);
        assert_ne!(previous.generation, changed.generation);
        assert_eq!(changed.stamps[&member].0, 7);
        std::fs::remove_file(&first).unwrap();
        let (_, offline) = refresh();
        assert!(!offline.files.contains_key(&item));
        assert_eq!(offline.items.get(&item), Some(&Unavailable::Missing));
        std::fs::write(&first, b"back").unwrap();
        let (_, online) = refresh();
        assert_ne!(offline.generation, online.generation);
        assert!(online.files.contains_key(&item));
        assert!(!online.items.contains_key(&item));
    }

    /// An open After Effects project is a file, but none of BAE's with footage
    /// in it, and a BAE project's file may be damaged: the footage next to
    /// them is found all the same.
    #[test]
    fn footage_next_to_any_project_file_is_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Assets")).unwrap();
        let path = dir.path().join("Assets/Paper.png");
        std::fs::write(&path, b"a picture").unwrap();
        let item = PrimPath::new("/assets/paper").unwrap();
        for (name, bytes) in [("Film.aep", b"RIFX\0\0"), ("Film.bae", b"damage")] {
            let project = dir.path().join(name);
            std::fs::write(&project, bytes).unwrap();
            let mut file = AssetFile::from_path(&path, Some(&project), false).unwrap();
            // Where it was on the computer of whoever made the project.
            file.original = "/Users/somebody/Assets/Paper.png".into();
            let inputs = Inputs {
                project: Some(project),
                files: vec![(item.clone(), Some(file))],
                ..Inputs::default()
            };
            let found = check(&inputs, None, &mut FolderLook::default());
            assert_eq!(found.items.get(&item), None, "{name}");
            assert_eq!(
                found.files.get(&item).and_then(|p| p.file_name()),
                path.file_name(),
                "{name}"
            );
        }
    }

    /// A file that is gone is missing; one the decoders failed to open
    /// cannot be read (#869: never silently transparent); a good one is
    /// neither.
    #[test]
    fn missing_and_unreadable_footage_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let assets = bae_render::AssetFiles::new(None);
        let file = |name: &str| {
            let path = dir.path().join(name);
            bae_render::fixture::write_label_png(&path, 8, 8, 0.0).unwrap();
            let file = AssetFile::from_path(&path, None, false).unwrap();
            // The media library keys decoder errors by the path the renderer opens.
            let location = assets.locator().locate(&file);
            (location.path().unwrap().to_owned(), file)
        };
        let (gone, gone_file) = file("gone.png");
        std::fs::remove_file(&gone).unwrap();
        let (bad, bad_file) = file("clip.png");
        // Truncate an imported PNG to its signature.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&bad)
            .unwrap()
            .set_len(8)
            .unwrap();
        let (good, good_file) = file("good.png");
        let library = bae_media::MediaLibrary::new(
            bae_media::MediaFormats::builtin(),
            Arc::new(bae_media::FrameCache::new(1 << 20)),
        );
        let options = bae_media::OpenOptions::default();
        let error = library.info(&bad, &options).unwrap_err();
        assert!(
            matches!(error, bae_media::MediaError::Decode { .. }),
            "{error}"
        );
        library.info(&good, &options).unwrap();
        let p = |s: &str| PrimPath::new(s).unwrap();
        let found = check(
            &Inputs {
                files: vec![
                    (p("/assets/gone"), Some(gone_file)),
                    (p("/assets/clip"), Some(bad_file)),
                    (p("/assets/good"), Some(good_file)),
                    (p("/assets/placeholder"), None),
                ],
                ..Inputs::default()
            },
            Some(&library),
            &mut FolderLook::default(),
        )
        .items;
        assert_eq!(found.get(&p("/assets/gone")), Some(&Unavailable::Missing));
        assert_eq!(
            found.get(&p("/assets/clip")),
            Some(&Unavailable::Unreadable(error.to_string()))
        );
        assert_eq!(found.get(&p("/assets/good")), None);
        assert_eq!(
            found.get(&p("/assets/placeholder")),
            Some(&Unavailable::Missing)
        );
        // Relinked or reloaded: tried again.
        library.invalidate(&bad);
        assert_eq!(library.open_error(&bad, None), None);
    }

    /// Footage a package names only is found beside it, in one look for all of
    /// it, also when it comes there later.
    #[test]
    fn footage_beside_a_package_is_found_when_it_comes() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("Film.baez");
        bae_model::Project::new().write_baez(&package, &[]).unwrap();
        let p = |s: &str| PrimPath::new(s).unwrap();
        let files = ["a.png", "b.png"].map(|name| {
            let file = AssetFile {
                relative: None,
                original: format!("local:1/{name}"),
                size: 3,
                mtime_ms: None,
                hash: None,
                trim_start: None,
            };
            (p(&format!("/{}", &name[..1])), Some(file))
        });
        let inputs = Inputs {
            project: Some(package),
            files: files.to_vec(),
            ..Inputs::default()
        };
        let mut look = FolderLook::default();
        let missing = Some(&Unavailable::Missing);
        let first = check(&inputs, None, &mut look);
        assert_eq!(first.items.get(&p("/a")), missing);
        let folder = dir.path().join("footage");
        std::fs::create_dir(&folder).unwrap();
        let b = folder.join("b.png");
        std::fs::write(&b, b"png").unwrap();
        let next = check(&inputs, None, &mut look);
        assert_eq!(next.items.get(&p("/a")), missing);
        assert_eq!(next.items.get(&p("/b")), None);
        assert_eq!(next.files.get(&p("/b")), Some(&b));
        assert!(next.stamps.contains_key(&b));
    }

    /// The window gives the panels no media library of its own: footage the
    /// viewer's renderer could not read (a movie cut short) is found in the
    /// library the renderers share, and the Project panel and the Timeline
    /// mark it as they mark a missing file (#1175).
    #[test]
    fn footage_the_renderers_could_not_read_is_marked() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut.png");
        bae_render::fixture::write_label_png(&path, 8, 8, 0.0).unwrap();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let out = reg
            .execute(
                &mut stage,
                &author,
                "item.import",
                serde_json::json!({"files": [{"path": path}]}),
            )
            .unwrap()
            .output;
        let item = PrimPath::new(out["items"][0].as_str().unwrap()).unwrap();
        // Cut short after import, as a copy that stopped half way.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(8)
            .unwrap();
        // The viewer's renderer tries it, as when it draws the comp.
        let renderer = bae_render::Renderer::new(gpu.clone());
        let file = AssetFile::from_prim(&stage.prim(&item).unwrap()).unwrap();
        let opened = bae_render::AssetFiles::new(None).locator().locate(&file);
        let opened = opened.path().unwrap().to_owned();
        let error = renderer
            .media_library()
            .info(&opened, &bae_media::OpenOptions::default())
            .unwrap_err();
        let mut resources = Resources::new();
        resources.insert(gpu);
        let status = FootageStatus::default();
        let ctx = egui::Context::default();
        let started = Instant::now();
        let found = loop {
            let items = status.items(&stage, &resources, &ctx);
            if !items.is_empty() || started.elapsed() > Duration::from_secs(10) {
                break items;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(
            found.get(&item),
            Some(&Unavailable::Unreadable(error.to_string()))
        );
        drop(renderer);
    }
}

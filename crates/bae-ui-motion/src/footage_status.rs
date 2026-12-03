//! Footage AE shows as missing: its file is not found, or BAE cannot read
//! it (the decoder failed to open it). The Project panel and the Timeline
//! draw these items with AE's colour-bars icon; the renderer draws colour
//! bars for them. Checked off the UI thread (looking files up can take long
//! on network drives) when the project changes and every few seconds.

use bae_app::Resources;
use bae_model::{AssetFile, PrimPath, Stage};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Why an item cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unavailable {
    /// The file is not found.
    Missing,
    /// The file is there, but cannot be read (the decoder's message).
    Unreadable(String),
}

impl Unavailable {
    /// The hover text.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Missing => {
                bae_ui::tr("The file is missing. Colour bars are shown instead.").to_owned()
            }
            Self::Unreadable(why) => format!(
                "{} {why}",
                bae_ui::tr("BAE cannot read this file. Colour bars are shown instead.")
            ),
        }
    }
}

type Items = Arc<HashMap<PrimPath, Unavailable>>;

type Footage = Vec<(PrimPath, Option<AssetFile>)>;

/// The data used by the project and timeline panels when a new project opens.
/// Build it on the reader's thread while it still owns the incoming stage.
pub struct OpenedProjectIndex {
    revision: u64,
    footage: Arc<Footage>,
    pub first_comp: Option<PrimPath>,
    pub fonts: Vec<String>,
    #[cfg(windows)]
    effects: Arc<[String]>,
}

impl OpenedProjectIndex {
    #[cfg(windows)]
    pub fn effects_for(&self, stage: &Stage) -> Option<Arc<[String]>> {
        (self.revision == stage.revision()).then(|| self.effects.clone())
    }

    pub fn read(
        stage: &Stage,
        check_fonts: bool,
        progress: &bae_model::project::LoadObserver<'_>,
    ) -> std::io::Result<Self> {
        progress("Indexing project items", "", None)?;
        let paths = stage.traverse();
        let total = paths.len() as u64;
        let mut fonts = std::collections::BTreeSet::new();
        let mut footage = Vec::new();
        let mut first_comp = None;
        #[cfg(windows)]
        let mut effects = std::collections::BTreeSet::new();
        for (i, path) in paths.into_iter().enumerate() {
            if let Some(prim) = stage.prim(&path) {
                if i % 64 == 0 {
                    progress(
                        "Indexing project items",
                        &bae_motion::query::display_name(&prim),
                        Some((i as u64, total)),
                    )?;
                }
                #[cfg(windows)]
                if let Some(name) = bae_effects::enabled_project_effect(&prim) {
                    effects.insert(name.to_owned());
                }
                if check_fonts {
                    crate::dialogs::project_fonts::collect_fonts(&prim, &mut fonts);
                }
                if let Some(file) = footage_file(&prim) {
                    footage.push((path, file));
                } else if first_comp.is_none() && prim.is_a(&bae_model::PrimType::COMP) {
                    first_comp = Some(path);
                }
            }
        }
        progress("Indexing project items", "", Some((total, total)))?;
        Ok(Self {
            revision: stage.revision(),
            footage: Arc::new(footage),
            first_comp,
            fonts: fonts.into_iter().collect(),
            #[cfg(windows)]
            effects: effects.into_iter().collect(),
        })
    }
}

/// How often the files are looked up again while nothing changes.
const RECHECK: Duration = Duration::from_secs(4);

#[derive(Default)]
struct State {
    items: Items,
    /// The stage revision and time of the last check started.
    started: Option<(u64, Instant)>,
    running: bool,
}

/// The unavailable footage items of the open project.
#[derive(Default)]
pub(crate) struct FootageStatus {
    state: Arc<Mutex<State>>,
}

impl FootageStatus {
    /// The items known to be unavailable; starts a new check when the
    /// project changed or a few seconds passed.
    pub(crate) fn items(&self, stage: &Stage, resources: &Resources, ctx: &egui::Context) -> Items {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let due = match state.started {
            None => true,
            Some((revision, at)) => revision != stage.revision() || at.elapsed() >= RECHECK,
        };
        if due && !state.running {
            let files = resources
                .get::<OpenedProjectIndex>()
                .filter(|idx| idx.revision == stage.revision())
                .map(|idx| idx.footage.clone())
                .unwrap_or_else(|| Arc::new(footage_files(stage)));
            if files.is_empty() {
                state.items = Items::default();
                state.started = Some((stage.revision(), Instant::now()));
            } else {
                state.running = true;
                state.started = Some((stage.revision(), Instant::now()));
                let project = resources
                    .get::<bae_ui::files::ProjectFile>()
                    .and_then(|p| p.get());
                let library = resources.get::<Arc<bae_media::MediaLibrary>>().cloned();
                let shared = self.state.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("bae-footage-status".into())
                    .spawn(move || {
                        let items = Arc::new(check(project, library.as_deref(), &files));
                        let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                        if *state.items != *items {
                            ctx.request_repaint();
                        }
                        state.items = items;
                        state.running = false;
                    });
                if spawned.is_err() {
                    state.running = false;
                }
            }
        }
        state.items.clone()
    }
}

/// The footage items of `stage` with their files (`None`: a placeholder,
/// or an item whose file AE did not know).
fn footage_files(stage: &Stage) -> Vec<(PrimPath, Option<AssetFile>)> {
    stage
        .traverse()
        .into_iter()
        .filter_map(|item| {
            let prim = stage.prim(&item)?;
            footage_file(&prim).map(|file| (item, file))
        })
        .collect()
}

fn footage_file(prim: &bae_model::PrimView<'_>) -> Option<Option<AssetFile>> {
    if !prim.is_a(&bae_model::PrimType::ASSET) {
        return None;
    }
    let kind = prim.value("kind").and_then(bae_model::Value::as_str);
    if matches!(kind, Some("solid" | "audio" | "vector" | "model")) {
        return None;
    }
    Some(AssetFile::from_prim(prim))
}

/// Looks the files up as the renderer does.
fn check(
    project: Option<PathBuf>,
    library: Option<&bae_media::MediaLibrary>,
    files: &[(PrimPath, Option<AssetFile>)],
) -> HashMap<PrimPath, Unavailable> {
    let assets = match &project {
        Some(path) => match bae_render::AssetFiles::for_location(path, vec![]) {
            Ok(assets) => assets,
            Err(_) => return HashMap::new(),
        },
        None => bae_render::AssetFiles::new(None),
    };
    let mut out = HashMap::new();
    for (item, file) in files {
        let Some(file) = file else {
            out.insert(item.clone(), Unavailable::Missing);
            continue;
        };
        let location = assets.locator().locate(file);
        match location.path() {
            None => {
                out.insert(item.clone(), Unavailable::Missing);
            }
            Some(path) => {
                if let Some(why) = library.and_then(|l| l.open_error(path)) {
                    out.insert(item.clone(), Unavailable::Unreadable(why));
                }
            }
        }
    }
    out
}

/// AE's icon of a missing item: colour bars over a grey ramp.
pub(crate) fn paint_icon(p: &egui::Painter, rect: egui::Rect) {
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
            None,
            Some(&library),
            &[
                (p("/assets/gone"), Some(gone_file)),
                (p("/assets/clip"), Some(bad_file)),
                (p("/assets/good"), Some(good_file)),
                (p("/assets/placeholder"), None),
            ],
        );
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
        assert_eq!(library.open_error(&bad), None);
    }
}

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
                "{} {}",
                bae_ui::tr("BAE cannot read this file. Colour bars are shown instead."),
                bae_ui::tr(why)
            ),
        }
    }
}

type Items = Arc<HashMap<PrimPath, Unavailable>>;

/// How often the files are looked up again while nothing changes.
const RECHECK: Duration = Duration::from_secs(4);

#[derive(Default)]
struct State {
    items: Items,
    /// The stage revision and time of the last check started (the revision
    /// moves on without a check after edits that leave footage alone).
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
        let mut state = self.state.lock().unwrap();
        // Keeps the stage's change journal on: `footage_changed` reads it.
        let _ = stage.changes_since(stage.revision());
        let due = match state.started {
            None => true,
            Some((revision, at)) => {
                at.elapsed() >= RECHECK
                    || (revision != stage.revision() && {
                        let footage = footage_changed(stage, revision);
                        if !footage {
                            // A layer moved, a value changed: no footage
                            // listing and file check on the UI thread.
                            state.started = Some((stage.revision(), at));
                        }
                        footage
                    })
            }
        };
        if due && !state.running {
            let files = footage_files(stage);
            if files.is_empty() {
                state.items = Items::default();
                state.started = Some((stage.revision(), Instant::now()));
            } else {
                state.running = true;
                state.started = Some((stage.revision(), Instant::now()));
                let project = resources
                    .get::<bae_ui::files::ProjectFile>()
                    .and_then(|p| p.get());
                let library = crate::media_library::shared(resources);
                let shared = self.state.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("bae-footage-status".into())
                    .spawn(move || {
                        let items = Arc::new(check(project, library.as_deref(), files));
                        let mut state = shared.lock().unwrap();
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

/// Whether the edits since `revision` may have changed which footage items
/// there are or where their files are: anything but attribute changes of
/// prims that are not footage items (and a history that no longer reaches
/// back that far).
pub(crate) fn footage_changed(stage: &Stage, revision: u64) -> bool {
    let Some(mut events) = stage.changes_since(revision) else {
        return true;
    };
    events.any(|event| {
        event.changes.iter().any(|change| match change {
            bae_model::Change::AttrChanged { path, .. } => stage
                .prim(path)
                .is_none_or(|prim| prim.is_a(&bae_model::PrimType::ASSET)),
            _ => true,
        })
    })
}

/// The footage items of `stage` with their files (`None`: a placeholder,
/// or an item whose file AE did not know).
fn footage_files(stage: &Stage) -> Vec<(PrimPath, Option<AssetFile>)> {
    stage
        .traverse()
        .into_iter()
        .filter_map(|item| {
            let prim = stage.prim(&item)?;
            if !prim.is_a(&bae_model::PrimType::ASSET) {
                return None;
            }
            let kind = prim.value("kind").and_then(bae_model::Value::as_str);
            if matches!(kind, Some("solid" | "audio" | "vector" | "model")) {
                return None;
            }
            Some((item, AssetFile::from_prim(&prim)))
        })
        .collect()
}

/// Looks the files up as the renderer does.
fn check(
    project: Option<PathBuf>,
    library: Option<&bae_media::MediaLibrary>,
    files: Vec<(PrimPath, Option<AssetFile>)>,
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
            out.insert(item, Unavailable::Missing);
            continue;
        };
        let location = assets.locator().locate(&file);
        match location.path() {
            None => {
                out.insert(item, Unavailable::Missing);
            }
            Some(path) => {
                if let Some(why) = library.and_then(|l| l.open_error(path)) {
                    out.insert(item, Unavailable::Unreadable(why));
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
            vec![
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

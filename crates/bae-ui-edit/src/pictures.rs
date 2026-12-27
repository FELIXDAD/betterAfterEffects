//! Small pictures of what a source shows, for clips and for the Project panel. Every program
//! shares them ([`bae_ui_panels::thumbnails`]); here is which file and frame a clip shows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use bae_app::Resources;
use bae_model::{AssetFile, FrameRate, PrimPath, Stage, Time};
use bae_render::AssetFiles;
use bae_ui_panels::thumbnails::{Find, Thumbnails};
use egui::{Context, TextureHandle};

/// The files of a project, opened on the thread that reads when the first is looked for.
#[derive(Clone, Default)]
pub(crate) struct Files(Arc<Mutex<Option<OfProject>>>);

/// Where the project is, and where its files are.
type OfProject = (Option<PathBuf>, AssetFiles);

impl Files {
    /// Where `file` of the project that is open is now: found out on another thread.
    pub fn find(&self, resources: &Resources, file: &AssetFile) -> Find {
        let project = resources.get::<bae_ui::files::ProjectFile>();
        let project = project.and_then(|p| p.get());
        let (files, file) = (self.0.clone(), file.clone());
        Box::new(move || {
            let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
            let there = files.take_if(|(of, _)| *of == project);
            let (_, assets) = files.insert(there.unwrap_or_else(|| {
                let assets = AssetFiles::open(project.as_deref());
                (project, assets)
            }));
            let path = assets.resolve_file(&file).ok().flatten();
            path.or_else(|| Some(bae_model::asset::known(&file.original).as_ref().into()))
        })
    }
}

/// A file with pictures, and how many of them a second has.
#[derive(Clone)]
struct Shot {
    file: AssetFile,
    rate: FrameRate,
}

#[derive(Default)]
pub(crate) struct Pictures {
    files: Files,
    /// The files of sources, as of a version of the project.
    known: HashMap<PrimPath, Option<Shot>>,
    revision: u64,
}

impl Pictures {
    /// What `source` shows at `t`, once it is made. Only of files: a sequence or a composition
    /// would have to be rendered.
    pub fn of(
        &mut self,
        ctx: &Context,
        (stage, resources): (&Stage, &Resources),
        source: &PrimPath,
        t: Time,
    ) -> Option<TextureHandle> {
        if self.revision != stage.revision() {
            self.revision = stage.revision();
            self.known.clear();
        }
        let known = self.known.entry(source.clone());
        let shot = known.or_insert_with(|| shot(stage, source)).as_ref()?;
        let all = resources.get::<Arc<Thumbnails>>()?;
        let frame = shot.rate.time_to_frame(t.max(Time::ZERO));
        let find = || self.files.find(resources, &shot.file);
        all.get(ctx, &shot.file.original, frame, find)
    }
}

/// The file of `source`, when it has pictures.
fn shot(stage: &Stage, source: &PrimPath) -> Option<Shot> {
    let mut view = stage.prim(source)?;
    // A part of another item shows what that one does.
    if view.value("kind").and_then(|k| k.as_str()) == Some("subclip")
        && let Some(whole) = view.value("subclip:of").and_then(|v| v.as_prim_ref())
    {
        view = stage.prim(whole)?;
    }
    let seen = view.value("has_video").and_then(|v| v.as_bool());
    (seen != Some(false)).then_some(())?;
    let rate = bae_edit::query::source(stage, source)?.frame_rate;
    Some(Shot {
        file: AssetFile::from_prim(&view)?,
        rate: rate.unwrap_or(FrameRate::FPS_25),
    })
}

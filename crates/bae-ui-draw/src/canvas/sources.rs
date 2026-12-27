//! Letters and pictures for the canvas, on its own thread.

use std::sync::Arc;

use bae_draw::effects::Soft;
use bae_draw::scene::{Along, Sources};
use bae_interop_ai::drawn::Drawn;
use bae_model::{AssetFile, AssetResolver, PrimPath, Stage, TextDocument};
use bae_ui::files::ProjectFile;
use bae_vector::Picture;
use bae_vector::scene::DrawItem;

#[derive(Default)]
pub struct CanvasSources {
    /// Where the project is: files beside it are found by that.
    project: ProjectFile,
    drawn: Drawn,
}

impl CanvasSources {
    pub fn new(project: ProjectFile) -> Self {
        CanvasSources {
            project,
            ..Self::default()
        }
    }
}

impl Sources for CanvasSources {
    /// In a shape that is no box it is as in the box around that, so far.
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        along: Option<&Along>,
    ) -> Option<Vec<DrawItem>> {
        Some(self.drawn.text(text, along))
    }

    fn picture(&self, stage: &Stage, asset: &PrimPath) -> Option<Arc<Picture>> {
        let file = AssetFile::from_prim(&stage.prim(asset)?)?;
        let base = self
            .project
            .get()
            .and_then(|p| Some(p.parent()?.to_owned()));
        let found = AssetResolver::new(base, Vec::new()).resolve_recorded(&file);
        self.drawn.picture(found.path()?)
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }

    fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        self.drawn.soft(items, soft, resolution)
    }
}

//! What BAI has open and selected: the panels share it. Not in the project; commands are told
//! what they are about.

use std::sync::Arc;

use bae_app::Resources;
use bae_draw::query;
use bae_model::{PrimPath, Stage};
use parking_lot::Mutex;

/// An app resource.
pub type SharedDraw = Arc<Mutex<DrawState>>;

#[derive(Debug, Default)]
pub struct DrawState {
    drawing: Option<PrimPath>,
    /// Those whose tabs were closed.
    closed: Vec<PrimPath>,
    /// Where new artwork goes.
    layer: Option<PrimPath>,
    /// What menus and keys asked of the canvas, until it is drawn.
    asked: Vec<String>,
}

pub fn of(resources: &Resources) -> SharedDraw {
    resources.get::<SharedDraw>().cloned().unwrap_or_default()
}

impl DrawState {
    /// The drawings with a tab, in the order of the project.
    pub fn open(&self, stage: &Stage) -> Vec<PrimPath> {
        let mut all = query::drawings(stage);
        all.retain(|d| !self.closed.contains(d));
        all
    }

    /// The one that is worked on.
    pub fn drawing(&mut self, stage: &Stage) -> Option<PrimPath> {
        let open = self.open(stage);
        let there = |d: &PrimPath| open.contains(d);
        if !self.drawing.as_ref().is_some_and(there) {
            self.drawing = open.first().cloned();
            self.layer = None;
        }
        self.drawing.clone()
    }

    pub fn show(&mut self, drawing: PrimPath) {
        self.closed.retain(|d| *d != drawing);
        if self.drawing.as_ref() != Some(&drawing) {
            self.layer = None;
            self.drawing = Some(drawing);
        }
    }

    pub fn close(&mut self, drawing: PrimPath) {
        if self.drawing.as_ref() == Some(&drawing) {
            self.drawing = None;
        }
        self.closed.push(drawing);
    }

    /// The layer new artwork goes into: the one chosen, else the topmost.
    pub fn layer(&mut self, stage: &Stage) -> Option<PrimPath> {
        let drawing = self.drawing(stage)?;
        let there = |l: &PrimPath| {
            let layer = stage.prim(l);
            layer.is_some_and(|v| v.is_a(&bae_model::PrimType::ART_LAYER))
                && drawing.is_prefix_of(l)
        };
        if !self.layer.as_ref().is_some_and(there) {
            self.layer = query::layers(stage, &drawing).first().cloned();
        }
        self.layer.clone()
    }

    pub fn ask(&mut self, action: &str) {
        self.asked.push(action.to_owned());
    }

    pub fn asked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.asked)
    }

    pub fn choose_layer(&mut self, layer: PrimPath) {
        self.layer = Some(layer);
    }
}

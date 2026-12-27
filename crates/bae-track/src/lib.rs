//! Motion tracking without an interface: what follows points, masks, a whole
//! layer (to stabilize it) or a camera through the pictures of a layer. The
//! Tracker panel starts it for whoever sits in front of BAE, the agents' tools
//! for them, with a window or without one. What is found is kept by the commands
//! of `bae-motion` (`tracker.record`, `camera_tracker.record`, `attr.set_many`).
pub mod align;
pub mod camera;
pub mod features;
pub mod gpu;
mod packed;
pub mod shrink;
pub mod watch;
pub mod worker;

use std::{path::PathBuf, sync::Arc};

use bae_anim::{EvaluatedComp, glam::DVec2};
use bae_app::Registry;
use bae_model::PrimPath;
use bae_render::{Effect, Renderer, SourceProvider};

/// A layer by itself, without its effects, in a composition of its size, and
/// where that begins in the layer's own space.
pub type Alone = fn(&EvaluatedComp, &PrimPath) -> Option<(EvaluatedComp, DVec2)>;

/// What an analysis works with besides the project.
#[derive(Clone)]
pub struct Input {
    pub gpu: Arc<gpu::Ready>,
    pub sources: Option<Arc<Registry<dyn SourceProvider>>>,
    pub effects: Option<Arc<Registry<dyn Effect>>>,
    /// Where the project is, to find its footage from.
    pub project: Option<PathBuf>,
    pub alone: Alone,
    /// Somebody works in front of it: the analysis comes after what they do.
    pub behind: bool,
}

impl Input {
    /// Gives `renderer` the layers' sources and effects.
    fn provide(&self, renderer: &mut Renderer) {
        if let Some(sources) = &self.sources {
            for entry in sources.snapshot().iter() {
                renderer.providers_mut().register(entry.item().clone());
            }
        }
        if let Some(effects) = &self.effects {
            renderer.sync_effects(effects);
        }
    }
}

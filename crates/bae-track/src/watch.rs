//! What a running analysis reads of the project: edits elsewhere leave it be.
use bae_anim::LayerTiming;
use bae_model::{Change, PrimPath, Stage, Time};
use bae_motion::{query, tracker};

pub struct Watch {
    revision: u64,
    comp: PrimPath,
    /// The analyzed layer, and the comps and footage in it.
    sources: Vec<PrimPath>,
    /// The layer is analyzed without these.
    unseen: Vec<PrimPath>,
    /// The layer's place in time when the analysis began.
    timing: LayerTiming,
}
impl Watch {
    pub fn new(stage: &Stage, comp: &PrimPath, layer: &PrimPath) -> Self {
        let mut sources = vec![layer.clone()];
        let mut n = 0;
        while n < sources.len() {
            let path = &sources[n];
            let mut next = query::comp_layers(stage, path);
            if let Some(v) = stage
                .prim(path)
                .and_then(|p| query::static_value(&p, "source"))
                && let Some(source) = v.as_prim_ref()
            {
                next.push(source.clone());
            }
            for path in next {
                if !sources.contains(&path) {
                    sources.push(path);
                }
            }
            n += 1;
        }
        let revision = stage.revision();
        // The first read starts the stage's list of changes.
        let _ = stage.changes_since(revision);
        let unseen = ["effects", "masks", tracker::FOLDER];
        Self {
            revision,
            comp: comp.clone(),
            sources,
            unseen: unseen.iter().flat_map(|name| layer.child(name)).collect(),
            timing: query::key_timing(stage, layer),
        }
    }
    /// Where the layer has what was found at `times` now.
    pub fn follow<'a>(&self, stage: &Stage, times: impl Iterator<Item = &'a mut Time>) {
        let now = query::key_timing(stage, &self.sources[0]);
        for t in times {
            *t = query::moved_time(*t, &self.timing, &now);
        }
    }
    /// Whether an edit since the last call changed the picture, or by what
    /// `own` says about it, what is analyzed for. An edit too large for the
    /// stage to list counts.
    pub fn edited(&mut self, stage: &Stage, own: impl Fn(&Change) -> Option<bool>) -> bool {
        let events = stage.changes_since(self.revision);
        let edited = events.is_none_or(|events| {
            let mut changes = events.flat_map(|e| &e.changes);
            changes.any(|c| !harmless(c) && own(c).unwrap_or_else(|| self.sees(c)))
        });
        self.revision = stage.revision();
        edited
    }
    fn sees(&self, change: &Change) -> bool {
        let path = change.path();
        if self.unseen.iter().any(|at| at.is_prefix_of(path)) {
            return false;
        }
        let touches = |path: &PrimPath| {
            path == &self.comp
                || self
                    .sources
                    .iter()
                    .any(|src| src.is_prefix_of(path) || path.is_prefix_of(src))
        };
        touches(path) || matches!(change, Change::PrimMoved { from, .. } if touches(from))
    }
}
/// Edits no analysis sees: names, labels, switches of the panels, the work
/// area and markers.
fn harmless(change: &Change) -> bool {
    matches!(change, Change::AttrChanged { attr, .. } if matches!(
        attr.as_str(),
        "name" | "label" | "comment" | "shy" | "locked" | "solo" | "guide" | "guides"
            | "markers_locked" | "work_area_start" | "work_area_duration"
    ))
}

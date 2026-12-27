//! Drawings and photo documents that layers show ([`bae_model::document`]): which state of one a
//! frame is of. Whoever draws them ([`crate::VECTOR_FOOTAGE_PROVIDER`], [`crate::PHOTO_PROVIDER`])
//! gets the project as it was then.
//!
//! What a drawing says is hashed prim by prim and added up: somebody who drags an object of ten
//! thousand has that one hashed again.

use std::hash::{Hash, Hasher as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bae_model::{Change, PrimPath, Stage, Value};
use rustc_hash::{FxHashMap, FxHasher};

use crate::AssetFiles;

static PIXELS_CAME: AtomicU64 = AtomicU64::new(0);

/// Pixels are there that a photo document was drawn without: it is drawn again.
pub fn pixels_came() {
    PIXELS_CAME.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn pixels_came_at() -> u64 {
    PIXELS_CAME.load(Ordering::Relaxed)
}

/// What of a drawing is shown, at one state of the project.
#[derive(Clone)]
pub struct DrawingRef {
    /// The project then, only for reading.
    pub stage: Arc<Stage>,
    pub drawing: PrimPath,
    /// The drawing, one of its artboards or one of its layers.
    pub source: PrimPath,
    /// [`bae_model::document::BOARD`] of who shows it.
    pub board: Option<PrimPath>,
    /// Its pictures.
    pub files: AssetFiles,
    /// The prims outside of it that it shows something of: pictures, swatches of the project.
    pub shows: Arc<[PrimPath]>,
    /// Of all that affects how it looks.
    pub hash: u64,
}

impl std::fmt::Debug for DrawingRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawingRef")
            .field("source", &self.source)
            .field("board", &self.board)
            .field("hash", &self.hash)
            .finish_non_exhaustive()
    }
}

impl PartialEq for DrawingRef {
    fn eq(&self, other: &Self) -> bool {
        let of = |r: &Self| (r.hash, r.source.clone(), r.board.clone());
        of(self) == of(other)
    }
}

impl Eq for DrawingRef {}

impl Hash for DrawingRef {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (self.hash, &self.source, &self.board).hash(h);
    }
}

/// A drawing as it was read last.
struct Known {
    /// Of the project; what changed since then is no matter for it, or it is read again.
    revision: u64,
    stage: Arc<Stage>,
    prims: FxHashMap<PrimPath, u64>,
    shows: Arc<[PrimPath]>,
    /// All of them.
    sum: u64,
}

/// The drawings that were shown.
#[derive(Default)]
pub(crate) struct Drawings(FxHashMap<PrimPath, Known>);

impl std::fmt::Debug for Drawings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// `path` alone: what it is and says, and what is in it in which order.
fn hash_of(stage: &Stage, path: &PrimPath, shows: &mut Vec<PrimPath>) -> u64 {
    let mut h = FxHasher::default();
    path.hash(&mut h);
    if let Some(view) = stage.prim(path) {
        view.prim_type().hash(&mut h);
        let mut names = view.attr_names();
        names.sort_unstable();
        for name in names {
            let Some(value) = view.value(name) else {
                continue;
            };
            name.hash(&mut h);
            crate::input::hash_value(value, &mut h);
            if let Value::PrimRef(to) | Value::AssetRef(to) = value {
                shows.push(to.clone());
            }
        }
        stage.children(path).hash(&mut h);
    }
    h.finish()
}

impl Known {
    fn read(stage: &Stage, drawing: &PrimPath) -> Self {
        let mut prims = FxHashMap::default();
        let mut refs = Vec::new();
        let mut open = vec![drawing.clone()];
        while let Some(path) = open.pop() {
            open.extend(stage.children(&path));
            let hash = hash_of(stage, &path, &mut refs);
            prims.insert(path, hash);
        }
        refs.sort_unstable();
        refs.dedup();
        refs.retain(|r| !drawing.is_prefix_of(r));
        for path in &refs {
            let hash = hash_of(stage, path, &mut Vec::new());
            prims.insert(path.clone(), hash);
        }
        // (The stage writes its changes down from the first time on that somebody asks.)
        let _ = stage.changes_since(stage.revision());
        Known {
            revision: stage.revision(),
            stage: Arc::new(stage.reading_copy()),
            sum: prims.values().fold(0, |all, h| all.wrapping_add(*h)),
            shows: refs.into(),
            prims,
        }
    }

    /// Follows what changed. `false`: it is to be read again.
    fn follow(&mut self, stage: &Stage, drawing: &PrimPath) -> bool {
        if self.revision == stage.revision() {
            return true;
        }
        let Some(events) = stage.changes_since(self.revision) else {
            return false;
        };
        let mut again: Vec<&PrimPath> = Vec::new();
        for change in events.flat_map(|e| &e.changes) {
            let path = change.path();
            let from = match change {
                Change::PrimMoved { from, .. } => from,
                _ => path,
            };
            let is_ours = |p: &PrimPath| drawing.is_prefix_of(p) || self.prims.contains_key(p);
            // (What it is in can go with it.)
            let above = |p: &PrimPath| p.is_prefix_of(drawing);
            match change {
                Change::AttrChanged { .. } if is_ours(path) => again.push(path),
                Change::AttrChanged { .. } => {}
                _ if [path, from].into_iter().any(|p| is_ours(p) || above(p)) => return false,
                _ => {}
            }
        }
        self.revision = stage.revision();
        if again.is_empty() {
            return true;
        }
        again.sort_unstable();
        again.dedup();
        let mut refs = Vec::new();
        for path in again {
            let Some(was) = self.prims.get(path).copied() else {
                return false;
            };
            let now = hash_of(stage, path, &mut refs);
            self.sum = self.sum.wrapping_sub(was).wrapping_add(now);
            self.prims.insert(path.clone(), now);
        }
        // Another picture, another swatch.
        let known = |r: &PrimPath| drawing.is_prefix_of(r) || self.prims.contains_key(r);
        if !refs.iter().all(known) {
            return false;
        }
        self.stage = Arc::new(stage.reading_copy());
        true
    }
}

impl Drawings {
    /// `source` of `drawing`, as it is now.
    pub fn get(
        &mut self,
        stage: &Stage,
        drawing: &PrimPath,
        source: &PrimPath,
        board: Option<PrimPath>,
        files: &AssetFiles,
    ) -> DrawingRef {
        let known = self.0.remove(drawing);
        let known = known.and_then(|mut k| k.follow(stage, drawing).then_some(k));
        let known = known.unwrap_or_else(|| Known::read(stage, drawing));
        let mut h = FxHasher::default();
        known.sum.hash(&mut h);
        // Its pictures as their files are, its letters as the fonts are.
        for path in &*known.shows {
            let file = stage.prim(path).and_then(|v| files.file(&v).ok().flatten());
            file.as_deref().and_then(|f| files.stamp(f)).hash(&mut h);
            file.hash(&mut h);
        }
        crate::anim::font_revision().hash(&mut h);
        let out = DrawingRef {
            stage: known.stage.clone(),
            drawing: drawing.clone(),
            source: source.clone(),
            board,
            files: files.clone(),
            shows: known.shows.clone(),
            hash: h.finish(),
        };
        self.0.insert(drawing.clone(), known);
        out
    }
}

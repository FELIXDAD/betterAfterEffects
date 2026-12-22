//! The documents of every line of a project (`docs/spec/sync.md` §5.7). The
//! line being edited is the app's stage; [`Lines`] holds the others, and
//! [`ProjectDocs::with_lines`] syncs them all.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use bae_model::loro::{ExportMode, Frontiers, LoroDoc, VersionVector};
use bae_model::{Stage, StageEvent, Sublayer, SublayerId};

use crate::branch::{BranchId, Line};
use crate::docs::Imported;
use crate::error::SyncError;
use crate::history::{History, ProjectVersion, layer_at};

/// Folder of the branches' documents inside a `.bae` directory:
/// `branches/<branch-id>/<sublayer-id>.loro` (`/` in sublayer IDs makes
/// subfolders, as in `sublayers/`).
pub const BRANCHES_DIR: &str = "branches";
const SNAPSHOT_EXT: &str = "loro";

/// A branch's documents, forked from `stage` (the documents of its source
/// line) at `base`: each sublayer of `layer_stack` at its version in `base`,
/// as a new document that writes with its own peer. Nothing is written: the
/// fork shares the source's history up to `base`, so merging either way later
/// is a Loro import.
pub fn fork(
    stage: &Stage,
    base: &ProjectVersion,
    layer_stack: &[SublayerId],
) -> Result<Stage, SyncError> {
    let mut layers = Vec::new();
    for id in layer_stack {
        if let Some(live) = stage.sublayer(id) {
            layers.push(layer_at(live, &base.get(id))?.into_owned()?);
        }
    }
    let mut fork = Stage::from_sublayers(layers)?;
    if fork.sublayer(stage.edit_target()).is_some() {
        fork.set_edit_target(stage.edit_target())?;
    }
    Ok(fork)
}

/// The lines not being edited, kept in sync like the one that is. A line
/// edited earlier in this session keeps its stage (and with it its undo
/// history); one never opened is plain Loro documents without a prim mirror
/// (collaborators' edits on it cost an import, no mirror rebuild) until it is.
#[derive(Default)]
pub struct Lines {
    idle: BTreeMap<Line, Idle>,
}

enum Idle {
    Stage(Box<Stage>),
    Docs(BTreeMap<SublayerId, LoroDoc>),
}

impl std::fmt::Debug for Lines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.idle.keys()).finish()
    }
}

/// What [`Lines::refresh`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Branches someone else made, now here.
    pub added: Vec<BranchId>,
    /// Branches deleted, gone from here.
    pub removed: Vec<BranchId>,
    /// The line being edited was a branch someone deleted: switch away
    /// ([`Lines::switch`] to [`Line::Main`]).
    pub active_removed: bool,
}

impl Lines {
    pub fn new() -> Self {
        Self::default()
    }

    /// The idle lines.
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.idle.keys()
    }

    /// An idle line's stage, if it was edited in this session (the main line
    /// always was).
    pub fn stage(&self, line: &Line) -> Option<&Stage> {
        match self.idle.get(line)? {
            Idle::Stage(s) => Some(&**s),
            Idle::Docs(_) => None,
        }
    }

    /// [`Lines::stage`], to change (saving swaps the main line's in).
    pub fn stage_mut(&mut self, line: &Line) -> Option<&mut Stage> {
        match self.idle.get_mut(line)? {
            Idle::Stage(s) => Some(&mut **s),
            Idle::Docs(_) => None,
        }
    }

    /// Hand a line's documents over (a branch just made here: [`fork`]).
    pub fn insert(&mut self, line: Line, stage: Stage) {
        self.idle.insert(line, Idle::Stage(Box::new(stage)));
    }

    /// Edit `to` instead of `active`: `stage` goes idle as `active`, and the
    /// idle `to` (its stage, or one built from its documents) takes its place.
    pub fn switch(
        &mut self,
        stage: &mut Stage,
        active: &mut Line,
        to: &Line,
        history: &History,
    ) -> Result<(), SyncError> {
        if to == active {
            return Ok(());
        }
        if let Some(Idle::Docs(docs)) = self.idle.get(to) {
            let stack = stack_of(to, history).unwrap_or_else(|| docs.keys().cloned().collect());
            let built = stage_of(docs, &stack)?;
            self.idle.insert(to.clone(), Idle::Stage(Box::new(built)));
        }
        let Some(Idle::Stage(next)) = self.idle.remove(to) else {
            return Err(SyncError::UnknownBranch(
                to.branch().map_or_else(String::new, BranchId::to_string),
            ));
        };
        let previous = std::mem::replace(stage, *next);
        self.idle
            .insert(active.clone(), Idle::Stage(Box::new(previous)));
        *active = to.clone();
        Ok(())
    }

    /// A copy of an idle line, pinned now and built on the caller's thread
    /// (merging reads lines on a background thread).
    #[allow(clippy::type_complexity)]
    pub fn snapshot_reader(
        &self,
        line: &Line,
        history: &History,
    ) -> Option<Box<dyn FnOnce() -> Result<Stage, SyncError> + Send>> {
        match self.idle.get(line)? {
            Idle::Stage(s) => {
                let read = s.snapshot_reader();
                Some(Box::new(move || Ok(read()?)))
            }
            Idle::Docs(docs) => {
                let stack = stack_of(line, history)?;
                let pinned: Vec<(SublayerId, LoroDoc, Frontiers)> = stack
                    .iter()
                    .filter_map(|id| {
                        let doc = docs.get(id)?;
                        Some((id.clone(), doc.clone(), doc.state_frontiers()))
                    })
                    .collect();
                Some(Box::new(move || {
                    let mut layers = Vec::new();
                    for (id, doc, at) in pinned {
                        let bytes = doc.export(ExportMode::SnapshotAt {
                            version: Cow::Owned(at),
                        })?;
                        layers.push(Sublayer::from_snapshot(id, &bytes)?);
                    }
                    Ok(Stage::from_sublayers(layers)?)
                }))
            }
        }
    }

    /// Follow the history: a branch someone else made gets its documents
    /// (forked here from its source line when that already has the base,
    /// else empty ones the sync fills, the base included); a deleted branch is
    /// dropped; a sublayer added to a branch's stack gets an empty document
    /// (the sync fills it), at its place in the stack when the branch is
    /// being edited. `active` is the line in `stage`.
    pub fn refresh(
        &mut self,
        history: &History,
        active: &Line,
        stage: &mut Stage,
    ) -> Result<Refreshed, SyncError> {
        let branches = history.branches();
        let mut out = Refreshed::default();
        let listed: Vec<Line> = branches
            .iter()
            .map(|b| Line::Branch(b.id.clone()))
            .collect();
        self.idle.retain(|line, _| {
            let keep = *line == Line::Main || listed.contains(line);
            if !keep && let Line::Branch(b) = line {
                out.removed.push(b.clone());
            }
            keep
        });
        if active.branch().is_some() && !listed.contains(active) {
            out.active_removed = true;
        }
        for b in &branches {
            let line = Line::Branch(b.id.clone());
            if line == *active {
                add_missing(stage, &b.layer_stack)?;
                continue;
            }
            match self.idle.get_mut(&line) {
                Some(Idle::Stage(s)) => add_missing(s, &b.layer_stack)?,
                Some(Idle::Docs(docs)) => {
                    for id in &b.layer_stack {
                        docs.entry(id.clone()).or_insert_with(new_doc);
                    }
                }
                None => {
                    let source = if b.from == *active {
                        Some(&*stage)
                    } else {
                        self.stage(&b.from)
                    };
                    let forked = source
                        .filter(|s| ProjectVersion::current(s).includes(&b.base))
                        .map(|s| fork(s, &b.base, &b.layer_stack))
                        .transpose()?;
                    let idle = match forked {
                        Some(f) => Idle::Stage(Box::new(f)),
                        None => Idle::Docs(
                            b.layer_stack
                                .iter()
                                .map(|id| (id.clone(), new_doc()))
                                .collect(),
                        ),
                    };
                    self.idle.insert(line, idle);
                    out.added.push(b.id.clone());
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn version(&self, line: &Line, id: &SublayerId) -> Option<VersionVector> {
        match self.idle.get(line)? {
            Idle::Stage(s) => Some(s.sublayer(id)?.version()),
            Idle::Docs(d) => Some(d.get(id)?.oplog_vv()),
        }
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = (&Line, SublayerId)> {
        self.idle.iter().flat_map(|(line, idle)| {
            let ids: Vec<SublayerId> = match idle {
                Idle::Stage(s) => s.layer_stack().to_vec(),
                Idle::Docs(d) => d.keys().cloned().collect(),
            };
            ids.into_iter().map(move |id| (line, id))
        })
    }

    pub(crate) fn export(
        &self,
        line: &Line,
        id: &SublayerId,
        mode: ExportMode<'_>,
    ) -> Result<Vec<u8>, SyncError> {
        let unknown = || SyncError::InvalidDocKey(format!("{line:?}/{id}"));
        Ok(self.document(line, id).ok_or_else(unknown)?.export(mode)?)
    }

    pub(crate) fn document(&self, line: &Line, id: &SublayerId) -> Option<&LoroDoc> {
        match self.idle.get(line)? {
            Idle::Stage(s) => Some(s.sublayer(id)?.doc()),
            Idle::Docs(d) => d.get(id),
        }
    }

    pub(crate) fn import(
        &mut self,
        line: &Line,
        id: &SublayerId,
        blobs: &[Vec<u8>],
    ) -> Result<Imported, SyncError> {
        match self.idle.get_mut(line) {
            Some(Idle::Stage(s)) if s.sublayer(id).is_some() => {
                s.import_updates_batch(id, blobs)?;
            }
            Some(Idle::Docs(d)) if d.contains_key(id) => {
                d[id].import_batch(blobs)?;
            }
            _ => return Ok(Imported::UnknownDoc),
        }
        Ok(Imported::Done(None::<StageEvent>))
    }

    /// `history` and every branch's documents (the line being edited from
    /// `stage`) as a project saves them
    /// ([`bae_model::ProjectContents::with_side_docs`]); branches `history`
    /// does not list go.
    pub fn side_docs(
        &self,
        history: &History,
        active: &Line,
        stage: &Stage,
    ) -> bae_model::SideDocs {
        let mut docs = Vec::new();
        let mut add = |b: &BranchId, id: &SublayerId, doc: &LoroDoc| {
            let name = format!("{BRANCHES_DIR}/{b}/{id}.{SNAPSHOT_EXT}");
            docs.push((name, doc.clone()));
        };
        let of_stage = |s: &Stage| -> Vec<(SublayerId, LoroDoc)> {
            s.sublayers()
                .map(|l| (l.id().clone(), l.doc().clone()))
                .collect()
        };
        if let Line::Branch(b) = active {
            for (id, doc) in of_stage(stage) {
                add(b, &id, &doc);
            }
        }
        for (line, idle) in &self.idle {
            let Line::Branch(b) = line else { continue };
            match idle {
                Idle::Stage(s) => {
                    for (id, doc) in of_stage(s) {
                        add(b, &id, &doc);
                    }
                }
                Idle::Docs(d) => {
                    for (id, doc) in d {
                        add(b, id, doc);
                    }
                }
            }
        }
        bae_model::SideDocs {
            index: (crate::history::HISTORY_FILE.into(), history.doc().clone()),
            docs,
            folder: Some(bae_model::project::SideFolder {
                path: format!("{BRANCHES_DIR}/"),
                listed: history
                    .branches()
                    .into_iter()
                    .map(|b| b.id.to_string())
                    .collect(),
            }),
        }
    }

    /// Save every branch's documents under [`BRANCHES_DIR`] of a `.bae`
    /// directory (the line being edited from `stage`), and remove the folders
    /// of branches `history` no longer lists.
    pub fn save(
        &self,
        project: impl AsRef<Path>,
        history: &History,
        active: &Line,
        stage: &Stage,
    ) -> Result<(), SyncError> {
        let root = project.as_ref().join(BRANCHES_DIR);
        let write_line = |b: &BranchId, docs: Vec<(SublayerId, Vec<u8>)>| {
            let dir = root.join(b.as_str());
            for (id, bytes) in docs {
                write_atomic(&dir.join(format!("{id}.{SNAPSHOT_EXT}")), &bytes)?;
            }
            Ok::<_, SyncError>(())
        };
        if let Line::Branch(b) = active {
            write_line(b, stage_snapshots(stage)?)?;
        }
        for (line, idle) in &self.idle {
            let Line::Branch(b) = line else { continue };
            let docs = match idle {
                Idle::Stage(s) => stage_snapshots(s)?,
                Idle::Docs(d) => d
                    .iter()
                    .map(|(id, doc)| Ok((id.clone(), doc.export(ExportMode::Snapshot)?)))
                    .collect::<Result<_, SyncError>>()?,
            };
            write_line(b, docs)?;
        }
        let listed: Vec<String> = history
            .branches()
            .into_iter()
            .map(|b| b.id.to_string())
            .collect();
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() && !listed.contains(&name) {
                    let path = entry.path();
                    fs::remove_dir_all(&path).map_err(SyncError::io(&path))?;
                }
            }
        }
        Ok(())
    }

    /// Load the branches `history` lists from [`BRANCHES_DIR`] of the project
    /// at `project` (its file, or a `.bae` directory), as idle lines next to `main` (the main line, being
    /// edited). A branch without files (made by someone else and not saved
    /// here yet) is forked from `main` or made empty, as [`Lines::refresh`]
    /// does.
    pub fn load(
        project: impl AsRef<Path>,
        history: &History,
        main: &mut Stage,
    ) -> Result<Lines, SyncError> {
        let project = project.as_ref();
        let error = |e| crate::dir::file_error(project, e);
        let mut files = bae_model::project::ProjectDocs::open(project).map_err(error)?;
        let mut lines = Lines::new();
        for b in history.branches() {
            let mut docs = BTreeMap::new();
            for id in &b.layer_stack {
                let name = format!("{BRANCHES_DIR}/{}/{id}.{SNAPSHOT_EXT}", b.id);
                if let Some(bytes) = files.read(&name).map_err(error)? {
                    let doc = new_doc();
                    doc.import(&bytes)?;
                    docs.insert(id.clone(), doc);
                }
            }
            if !docs.is_empty() {
                lines
                    .idle
                    .insert(Line::Branch(b.id.clone()), Idle::Docs(docs));
            }
        }
        lines.refresh(history, &Line::Main, main)?;
        Ok(lines)
    }
}

fn new_doc() -> LoroDoc {
    let doc = LoroDoc::new();
    doc.set_record_timestamp(true);
    doc
}

/// A branch's layer stack, from its metadata.
fn stack_of(line: &Line, history: &History) -> Option<Vec<SublayerId>> {
    Some(history.branch(line.branch()?)?.layer_stack)
}

/// A stage of `docs` in `stack` order (copies: the stage writes with new peers).
fn stage_of(
    docs: &BTreeMap<SublayerId, LoroDoc>,
    stack: &[SublayerId],
) -> Result<Stage, SyncError> {
    let mut layers = Vec::new();
    for id in stack {
        if let Some(doc) = docs.get(id) {
            layers.push(Sublayer::from_snapshot(
                id.clone(),
                &doc.export(ExportMode::Snapshot)?,
            )?);
        }
    }
    Ok(Stage::from_sublayers(layers)?)
}

/// Empty sublayers for the IDs of `stack` the stage lacks, at their places.
fn add_missing(stage: &mut Stage, stack: &[SublayerId]) -> Result<(), SyncError> {
    for (i, id) in stack.iter().enumerate() {
        if stage.sublayer(id).is_none() {
            let index = stack[..i]
                .iter()
                .filter(|s| stage.sublayer(s).is_some())
                .count();
            stage.insert_sublayer(Sublayer::new(id.clone()), index)?;
        }
    }
    Ok(())
}

fn stage_snapshots(stage: &Stage) -> Result<Vec<(SublayerId, Vec<u8>)>, SyncError> {
    stage
        .layer_stack()
        .iter()
        .map(|id| {
            let layer = stage.sublayer(id).expect("in stack");
            Ok((id.clone(), layer.export_snapshot()?))
        })
        .collect()
}

/// Write through a temporary file and a rename.
fn write_atomic(path: &PathBuf, bytes: &[u8]) -> Result<(), SyncError> {
    let dir = path.parent().expect("inside the project");
    fs::create_dir_all(dir).map_err(SyncError::io(dir))?;
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        bae_model::durable::sync_file(&f)?;
        drop(f);
        fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        SyncError::io(path)(e)
    })
}

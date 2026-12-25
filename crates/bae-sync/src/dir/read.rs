//! Reading a shared project folder without joining it (spec 4.9).
//!
//! What `Project::open` reads, the base snapshots (`sublayers/*.loro`,
//! `history.loro`, `branches/`), is the project as it was when someone last
//! saved it. While it is shared, nobody saves: everyone's edits since are in
//! the logs under `updates/`. [`read_logs`] merges those in the way a link
//! reads them ([`DirTransport`]), but once and without being part of the
//! sharing: it writes nothing, takes no lock, publishes no presence and
//! cleans nothing up, so the people sharing the folder do not notice it.
//!
//! A folder others are writing to changes during the read. Every record says
//! which version of its document its writer had (spec 4.2), so the read is
//! consistent once each document holds what the records read claim; a log
//! that was listed and then gone before it was read (rewritten into another
//! by a takeover, spec 4.7) is read again from where its ops went. Until
//! then the folder is read again, a few times over a few seconds, and then
//! [`SyncError::FolderBusy`] says to try again.

use super::*;

use bae_model::{Stage, SublayerId};

use crate::branch::Line;
use crate::history::{HISTORY_FILE, History};
use crate::lines::{BRANCHES_DIR, Lines};

/// What [`read_logs`] merged in, and what the folder lacked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LogsRead {
    /// Records merged in: log records, and base snapshots with something
    /// the documents did not have yet.
    pub records: u64,
    /// Sublayers someone made that the stage did not have, added where a
    /// sharing app adds them (spec 2.5, `add_arriving_sublayers`): where
    /// their creators recorded putting them in the history; without that
    /// (made by an older build), at its weakest end, an agent's proposal
    /// layer at its strongest.
    pub added_sublayers: Vec<SublayerId>,
    /// Documents of which some record claims ops that no file in the folder
    /// holds, and that stayed so on a read with nothing new: a log deleted,
    /// cut short or replaced after others read it (spec 4.3, "重新开始不等于
    /// 修好"). The document holds all the folder has; the edits that were
    /// only in the lost log are not there for anyone.
    pub incomplete: Vec<DocKey>,
    /// Files left out because they are not intact and stayed so (a log whose
    /// first record is not a header, a base snapshot that does not decode):
    /// links skip them too.
    pub skipped: Vec<PathBuf>,
    /// Sublayers someone made that were not added, each with the one the
    /// stage has whose files they would share: their IDs differ only in case
    /// or Unicode normalization form (spec 4.1; two machines made them, or
    /// an earlier version did). Their edits are not in the stage; a sharing
    /// app leaves them out too.
    pub not_added: Vec<(SublayerId, SublayerId)>,
}

/// How long [`read_logs`] keeps reading a folder that keeps changing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patience {
    /// Reads of the whole folder at most.
    pub passes: u32,
    /// Time at most, from the first read.
    pub time: Duration,
    /// Wait before the second read; it doubles up to `MAX_WAIT`.
    pub first_wait: Duration,
}

/// Enough for a takeover or compaction to finish and for records written
/// in the meantime to arrive, on a slow file server too.
pub(crate) const PATIENCE: Patience = Patience {
    passes: 30,
    time: Duration::from_secs(10),
    first_wait: Duration::from_millis(10),
};

/// Longest wait between two reads.
const MAX_WAIT: Duration = Duration::from_millis(200);

/// Merge into `stage` (the main line; and into `history` and `lines`, when
/// given) what the shared project folder `folder` holds beyond what
/// `Project::open`, `History::load` and `Lines::load` read: every client's
/// log in `updates/`, and base snapshots newer than the ones read (someone
/// saved since) or of sublayers not in the stack. A sublayer only the logs
/// have is added where a sharing app adds a collaborator's
/// ([`LogsRead::added_sublayers`]: at the weakest end of the stack, an
/// agent's proposal layer at the strongest). A branch only the history lists is
/// added to `lines` (`Lines::refresh`); without `history`, branches are not
/// read, and without `lines` neither are their logs.
///
/// Read only: nothing in the folder is written, created or locked, so it
/// can be read while others share it, and by someone who may not write
/// it. A folder without `updates/` (never shared), a `.baez` file or any
/// other path that is not a folder has nothing to merge: `Ok` with nothing.
///
/// The result is consistent: every document holds all the ops the records
/// read claim, or [`LogsRead::incomplete`] lists it (the folder lacks them).
/// Errors: [`SyncError::NewerLog`] if a document read has a log this build
/// cannot read; [`SyncError::FolderBusy`] if the folder kept changing
/// for about 10 seconds (try again); [`SyncError::Io`] if a file cannot be
/// read. Blocks for as long as reading the folder takes: not on a UI thread.
pub fn read_logs(
    folder: impl AsRef<Path>,
    stage: &mut Stage,
    history: Option<&mut History>,
    lines: Option<&mut Lines>,
) -> Result<LogsRead, SyncError> {
    let Place { root, file, .. } = place(folder.as_ref());
    let mut targets = Targets {
        stage,
        history,
        lines,
    };
    read_logs_with(Reader::new(&root, file.as_deref()), &mut targets, PATIENCE)
}

/// [`read_logs`] of the logs in `root`, a team folder nobody works in: a log
/// of a newer version of BAE is left out ([`LogsRead::skipped`]) instead of
/// failing the read.
pub(super) fn read_all_of(
    root: &Path,
    stage: &mut Stage,
    history: Option<&mut History>,
    lines: Option<&mut Lines>,
) -> Result<LogsRead, SyncError> {
    let mut targets = Targets {
        stage,
        history,
        lines,
    };
    let mut reader = Reader::new(root, None);
    reader.skip_newer = true;
    read_logs_with(reader, &mut targets, PATIENCE)
}

/// What the logs in a team folder claim to hold together ([`claims`]).
pub(super) struct Claims {
    /// The version of each document.
    pub claimed: BTreeMap<DocKey, VersionVector>,
    /// Some of what is in them cannot be read: a damaged log, a record in the
    /// middle of one that is not intact (what follows it is not read), a log
    /// or a record of a newer version of BAE. Not the last record of a log cut
    /// off while it was written: there was never more of it.
    pub unreadable: bool,
}

/// What the logs in the team folder `root` claim, but those of `except`.
pub(super) fn claims(root: &Path, except: Option<&ClientId>) -> Result<Claims, SyncError> {
    let mut reader = Reader::new(root, None);
    reader.except = except.map(|c| c.as_str().to_owned());
    if reader.pass()?.unsettled {
        // Once more: then a damaged one is known as such.
        reader.pass()?;
    }
    Ok(Claims {
        unreadable: !(reader.newer.is_empty()
            && reader.skipped.is_empty()
            && reader.not_understood.is_empty()),
        claimed: reader.claimed,
    })
}

pub(crate) fn read_logs_with(
    mut reader: Reader,
    targets: &mut Targets<'_>,
    patience: Patience,
) -> Result<LogsRead, SyncError> {
    let folder = reader.root.clone();
    let mut out = LogsRead::default();
    if !folder.join(UPDATES).is_dir() {
        return Ok(out);
    }
    // Records of documents not held (yet): a branch the history read so far
    // does not list, a deleted one.
    let mut waiting = Vec::new();
    let started = Instant::now();
    let mut wait = patience.first_wait;
    let mut passes = 0;
    loop {
        passes += 1;
        let pass = reader.pass()?;
        waiting.extend(pass.records);
        waiting = targets.merge(waiting, &mut out)?;
        if !reader.skip_newer
            && let Some((path, version)) = reader
                .newer
                .iter()
                .find(|(doc, _)| targets.version(doc).is_some())
                .map(|(_, found)| found.clone())
        {
            return Err(SyncError::NewerLog { path, version });
        }
        let unmet: Vec<DocKey> = reader
            .claimed
            .iter()
            .filter(|(doc, claim)| {
                targets
                    .version(doc)
                    .is_some_and(|have| !have.includes_vv(claim))
            })
            .map(|(doc, _)| doc.clone())
            .collect();
        // Done when nothing listed went missing before it was read and
        // either every claim is met, or a second read found nothing new to
        // meet them with (the folder lacks those ops).
        if !pass.unsettled && (unmet.is_empty() || (passes > 1 && !pass.grew)) {
            out.incomplete = unmet;
            out.skipped = reader.skipped.into_iter().collect();
            let newer = reader.newer.into_values().map(|(path, _)| path);
            out.skipped.extend(newer.filter(|_| reader.skip_newer));
            return Ok(out);
        }
        if passes >= patience.passes || started.elapsed() >= patience.time {
            return Err(SyncError::FolderBusy(folder));
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(MAX_WAIT);
    }
}

/// A file's length and modification time: a base snapshot that has them
/// again was not changed.
type Stamp = (u64, Option<SystemTime>);

/// The documents [`read_logs`] merges into.
pub(crate) struct Targets<'a> {
    pub stage: &'a mut Stage,
    pub history: Option<&'a mut History>,
    pub lines: Option<&'a mut Lines>,
}

/// A record read: its document, the version it claims, its payload.
type Record = (DocKey, VersionVector, Vec<u8>);

impl Targets<'_> {
    /// `None`: the document is not held.
    fn version(&self, doc: &DocKey) -> Option<VersionVector> {
        match doc.line_sublayer() {
            None => self.history.as_ref().map(|h| h.version()),
            Some((Line::Main, id)) => Some(self.stage.sublayer(id)?.version()),
            Some((line, id)) => self.lines.as_ref()?.version(&line, id),
        }
    }

    /// Import `records`: the history first (it lists the branches), then
    /// the main line (a branch is forked from it), then the branches.
    /// Returns the records of documents not held.
    fn merge(
        &mut self,
        records: Vec<Record>,
        out: &mut LogsRead,
    ) -> Result<Vec<Record>, SyncError> {
        let (history, rest): (Vec<Record>, Vec<Record>) =
            records.into_iter().partition(|r| r.0 == DocKey::History);
        let (main, branches): (Vec<Record>, Vec<Record>) = rest
            .into_iter()
            .partition(|r| matches!(r.0.line_sublayer(), Some((Line::Main, _))));
        let mut left = self.import(history, out)?;
        let mut arrived: Vec<SublayerId> = Vec::new();
        for (doc, ..) in &main {
            if let Some((Line::Main, id)) = doc.line_sublayer()
                && self.stage.sublayer(id).is_none()
            {
                // Not one whose files another's are, here or among those
                // arriving (the first of them is added).
                let existing = self
                    .stage
                    .sublayer_sharing_files(id)
                    .or_else(|| arrived.iter().find(|a| *a != id && a.same_file_as(id)));
                if let Some(existing) = existing {
                    let clash = (id.clone(), existing.clone());
                    if !out.not_added.contains(&clash) {
                        out.not_added.push(clash);
                    }
                    continue;
                }
                if !arrived.contains(id) {
                    arrived.push(id.clone());
                }
            }
        }
        let placements = self
            .history
            .as_ref()
            .map(|h| h.placements())
            .unwrap_or_default();
        let added = crate::docs::add_arriving_sublayers(
            self.stage,
            &arrived,
            &mut BTreeSet::new(),
            &placements,
            None,
        );
        out.added_sublayers.extend(added.added);
        if let Some((_, error)) = added.refused.into_iter().next() {
            return Err(error);
        }
        left.extend(self.import(main, out)?);
        if let (Some(history), Some(lines)) = (self.history.as_deref(), self.lines.as_deref_mut()) {
            lines.refresh(history, &Line::Main, self.stage)?;
        }
        left.extend(self.import(branches, out)?);
        Ok(left)
    }

    /// Import each document's records in one batch, but those it contains
    /// already; return the records of documents not held.
    fn import(
        &mut self,
        records: Vec<Record>,
        out: &mut LogsRead,
    ) -> Result<Vec<Record>, SyncError> {
        let mut by_doc: BTreeMap<DocKey, Vec<(VersionVector, Vec<u8>)>> = BTreeMap::new();
        for (doc, version, data) in records {
            by_doc.entry(doc).or_default().push((version, data));
        }
        let mut left = Vec::new();
        for (doc, batch) in by_doc {
            let Some(have) = self.version(&doc) else {
                left.extend(batch.into_iter().map(|(v, d)| (doc.clone(), v, d)));
                continue;
            };
            let blobs: Vec<Vec<u8>> = batch
                .into_iter()
                .filter(|(version, _)| !have.includes_vv(version))
                .map(|(_, data)| data)
                .collect();
            if blobs.is_empty() {
                continue;
            }
            out.records += blobs.len() as u64;
            match doc.line_sublayer() {
                None => {
                    let history = self.history.as_deref_mut().expect("held");
                    for blob in &blobs {
                        history.import(blob)?;
                    }
                }
                Some((Line::Main, id)) => {
                    self.stage.import_updates_batch(id, &blobs)?;
                }
                Some((line, id)) => {
                    let lines = self.lines.as_deref_mut().expect("held");
                    lines.import(&line, id, &blobs)?;
                }
            }
        }
        Ok(left)
    }
}

/// What one read of the folder found.
#[derive(Default)]
struct Pass {
    records: Vec<Record>,
    /// Something new was read (records appended, a log rewritten, a base
    /// snapshot saved).
    grew: bool,
    /// A file listed was gone before it was read (a log taken over and
    /// deleted: its ops may be in another log, rewritten after this read
    /// passed it), or is not intact yet (being written): read again.
    unsettled: bool,
}

#[derive(Default)]
struct LogSource {
    generation: Option<String>,
    /// Where the records not read yet start.
    offset: u64,
    /// When its header was not intact: the file as it was then.
    unreadable: Option<Stamp>,
}

#[derive(Default)]
struct BaseSource {
    /// The file as it was when read.
    stamp: Option<Stamp>,
    unreadable: Option<Stamp>,
}

pub(crate) struct Reader {
    root: PathBuf,
    /// Not the logs of this client.
    except: Option<String>,
    /// Logs of a newer version of BAE do not fail the read.
    skip_newer: bool,
    /// The project's file, whose documents are the base snapshots then, and
    /// its length and time when read.
    file: Option<PathBuf>,
    file_seen: Option<Stamp>,
    logs: BTreeMap<PathBuf, LogSource>,
    bases: BTreeMap<PathBuf, BaseSource>,
    /// Per document, the union of the versions the records read claim.
    claimed: BTreeMap<DocKey, VersionVector>,
    /// Logs of a newer format, by document: the first found, its version.
    newer: BTreeMap<DocKey, (PathBuf, u64)>,
    skipped: BTreeSet<PathBuf>,
    /// Logs with something in them that is not read ([`Claims::unreadable`]).
    not_understood: BTreeSet<PathBuf>,
}

impl Reader {
    pub(crate) fn new(root: &Path, file: Option<&Path>) -> Self {
        Reader {
            root: root.to_owned(),
            except: None,
            skip_newer: false,
            file: file.map(Path::to_owned),
            file_seen: None,
            logs: BTreeMap::new(),
            bases: BTreeMap::new(),
            claimed: BTreeMap::new(),
            newer: BTreeMap::new(),
            skipped: BTreeSet::new(),
            not_understood: BTreeSet::new(),
        }
    }

    /// Read what is new in every log and base snapshot (the files a
    /// [`DirTransport`] polls, presence aside).
    fn pass(&mut self) -> Result<Pass, SyncError> {
        let mut pass = Pass::default();
        // In path order: the same from one read to the next (and in tests).
        let mut logs = walk(&self.root.join(UPDATES), LOG_EXT);
        logs.cold_sort_by(|a, b| a.2.cmp(&b.2));
        for (dir_rel, owner, path) in logs {
            if self.except.as_ref() == Some(&owner) {
                continue;
            }
            let Ok(doc) = DocKey::parse(&dir_rel) else {
                self.not_understood.insert(path);
                continue;
            };
            {
                self.read_log(doc, &path, &mut pass)?;
                #[cfg(test)]
                seam::after_log(&path);
            }
        }
        if self.file.is_some() {
            self.read_file(&mut pass)?;
            return Ok(pass);
        }
        for (dir_rel, stem, path) in walk(&self.root.join(SUBLAYERS), SNAPSHOT_EXT) {
            let id = if dir_rel.is_empty() {
                stem
            } else {
                format!("{dir_rel}/{stem}")
            };
            if let Ok(doc @ DocKey::Sublayer(_)) = DocKey::parse(&id) {
                self.read_base(doc, &path, &mut pass)?;
            }
        }
        for (dir_rel, stem, path) in walk(&self.root.join(BRANCHES_DIR), SNAPSHOT_EXT) {
            let key = format!("{}{dir_rel}/{stem}", DocKey::BRANCH_PREFIX);
            if let Ok(doc @ DocKey::Branch(_)) = DocKey::parse(&key) {
                self.read_base(doc, &path, &mut pass)?;
            }
        }
        let history = self.root.join(HISTORY_FILE);
        if history.is_file() {
            self.read_base(DocKey::History, &history, &mut pass)?;
        }
        Ok(pass)
    }

    /// The documents in the project's file, once per save of it.
    fn read_file(&mut self, pass: &mut Pass) -> Result<(), SyncError> {
        let Some(file) = self.file.clone() else {
            return Ok(());
        };
        let stamp = fs::metadata(&file)
            .ok()
            .map(|m| (m.len(), m.modified().ok()));
        if stamp.is_none() || stamp == self.file_seen {
            return Ok(());
        }
        let mut docs = bae_model::project::ProjectDocs::open(&file)
            .map_err(|e| super::file_error(&file, e))?;
        for (doc, version, data) in super::single::read_docs(&file, &mut docs)? {
            self.claim(&doc, &version);
            pass.records.push((doc, version, data));
        }
        pass.grew = true;
        self.file_seen = stamp;
        Ok(())
    }

    fn claim(&mut self, doc: &DocKey, version: &VersionVector) {
        self.claimed.entry(doc.clone()).or_default().merge(version);
    }

    /// The records of `path` not read yet; all of them again if it was
    /// rewritten (a new generation: a compaction or takeover, whose
    /// snapshot holds everything the old one had).
    fn read_log(&mut self, doc: DocKey, path: &Path, pass: &mut Pass) -> Result<(), SyncError> {
        let mut f = match super::open_log_to_read(path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                pass.unsettled = true;
                return Ok(());
            }
            Err(e) => return Err(SyncError::io(path)(e)),
        };
        let header = read_header_kind(&mut f).map_err(SyncError::io(path))?;
        let src = self.logs.entry(path.to_owned()).or_default();
        let (header, header_len) = match header {
            Header::Known(header, len) => (header, len),
            Header::Newer(version) => {
                self.newer
                    .entry(doc)
                    .or_insert_with(|| (path.to_owned(), version));
                return Ok(());
            }
            // Being created (the header is written first, in one go) or
            // damaged: read again; skipped once it is the same file again.
            Header::Unreadable => {
                let stamp = f.metadata().ok().map(|m| (m.len(), m.modified().ok()));
                if stamp.is_some() && src.unreadable == stamp {
                    self.skipped.insert(path.to_owned());
                } else {
                    src.unreadable = stamp;
                    pass.unsettled = true;
                }
                return Ok(());
            }
        };
        src.unreadable = None;
        self.skipped.remove(path);
        // Another spelling of the document's folder is fine (spec 4.1): the
        // records name their document, as links read them.
        if header.doc != doc.as_str() && file_key_of(&header.doc) != file_key(&doc) {
            self.not_understood.insert(path.to_owned());
            return Ok(());
        }
        if src.generation.as_deref() != Some(header.generation.as_str()) {
            src.generation = Some(header.generation);
            src.offset = header_len;
        }
        f.seek(SeekFrom::Start(src.offset))
            .map_err(SyncError::io(path))?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(SyncError::io(path))?;
        // Up to a record being appended (torn) or damaged, as links read.
        let (payloads, consumed) = parse_records(&buf);
        src.offset += consumed as u64;
        pass.grew |= consumed > 0;
        // What a record cut off left, or zeros: the length grew, the data never
        // came (an SMB client, #1242; a power cut).
        let rest = &buf[consumed..];
        let mut understood = super::cut_off(rest) || rest.iter().all(|b| *b == 0);
        for payload in payloads {
            match Message::decode(payload) {
                Ok(
                    Message::Updates { doc, version, data }
                    | Message::Snapshot { doc, version, data },
                ) => {
                    self.claim(&doc, &version);
                    pass.records.push((doc, version, data));
                }
                // Nothing in it to keep.
                Ok(_) => {}
                Err(_) => understood = false,
            }
        }
        if !understood {
            self.not_understood.insert(path.to_owned());
        }
        Ok(())
    }

    /// A base snapshot, once per version of the file.
    fn read_base(&mut self, doc: DocKey, path: &Path, pass: &mut Pass) -> Result<(), SyncError> {
        let gone = |pass: &mut Pass| {
            pass.unsettled = true;
            Ok(())
        };
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return gone(pass),
            Err(e) => return Err(SyncError::io(path)(e)),
        };
        let stamp = (meta.len(), meta.modified().ok());
        let src = self.bases.entry(path.to_owned()).or_default();
        if src.stamp == Some(stamp) {
            return Ok(());
        }
        if src.unreadable == Some(stamp) {
            self.skipped.insert(path.to_owned());
            return Ok(());
        }
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return gone(pass),
            Err(e) => return Err(SyncError::io(path)(e)),
        };
        // Half visible while it is being replaced (spec 4.4), or damaged.
        let Ok(blob) = LoroDoc::decode_import_blob_meta(&bytes, true) else {
            src.unreadable = Some(stamp);
            pass.unsettled = true;
            return Ok(());
        };
        src.unreadable = None;
        src.stamp = Some(stamp);
        self.skipped.remove(path);
        pass.grew = true;
        self.claim(&doc, &blob.partial_end_vv);
        pass.records.push((doc, blob.partial_end_vv, bytes));
        Ok(())
    }
}

/// Test seams: what another process does while a folder is being read.
#[cfg(test)]
pub(crate) mod seam {
    use std::cell::RefCell;
    use std::path::Path;

    type Hook = Box<dyn FnMut(&Path)>;

    thread_local! {
        static AFTER_LOG: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// Run `hook` with each log's path right after it was read (this
    /// thread only), until [`clear`].
    pub fn set_after_log(hook: impl FnMut(&Path) + 'static) {
        AFTER_LOG.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
    }

    pub fn clear() {
        AFTER_LOG.with(|h| *h.borrow_mut() = None);
    }

    pub(super) fn after_log(path: &Path) {
        AFTER_LOG.with(|h| {
            if let Some(hook) = h.borrow_mut().as_mut() {
                hook(path);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use bae_model::project::Project;
    use bae_model::{AuthorId, Op, PrimPath, PrimType, Specifier, Value};

    use super::*;

    fn root() -> DocKey {
        DocKey::parse("root").unwrap()
    }

    fn comp() -> PrimPath {
        "/comps/main".parse().unwrap()
    }

    /// A saved project folder with `/comps/main` in `root`, and `updates/`.
    fn project(tmp: &Path) -> PathBuf {
        let dir = tmp.join("Film.bae");
        let mut project = Project::new();
        project
            .stage
            .transact(&AuthorId::system(), "base", |tx| {
                for (path, t) in [("/comps", "Folder"), ("/comps/main", "Comp")] {
                    tx.apply(Op::CreatePrim {
                        path: path.parse().unwrap(),
                        specifier: Specifier::Def,
                        prim_type: Some(PrimType::new(t)),
                        index: None,
                    })?;
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        project.save_as_folder(&dir).unwrap();
        fs::create_dir_all(dir.join(UPDATES).join("root")).unwrap();
        dir
    }

    /// A client's stage, opened from the folder's base snapshots.
    fn client(dir: &Path) -> Stage {
        Project::open(dir).unwrap().stage
    }

    fn set(stage: &mut Stage, attr: &str, value: f64) {
        stage
            .transact(&AuthorId::system(), "edit", |tx| {
                tx.apply(Op::SetValue {
                    path: comp(),
                    attr: attr.into(),
                    value: Some(Value::Float(value)),
                })
            })
            .unwrap();
    }

    fn value(stage: &Stage, attr: &str) -> Option<Value> {
        stage
            .sublayer(&SublayerId::root())?
            .attr(&comp(), attr)?
            .value
            .clone()
    }

    fn version(stage: &Stage) -> VersionVector {
        stage.sublayer(&SublayerId::root()).unwrap().version()
    }

    /// `stage`'s ops of `root` since `since`, as a log record.
    fn updates(stage: &Stage, since: &VersionVector) -> Vec<u8> {
        let layer = stage.sublayer(&SublayerId::root()).unwrap();
        record(&Message::Updates {
            doc: root(),
            version: layer.version(),
            data: layer.export_updates(since).unwrap(),
        })
    }

    fn snapshot(stage: &Stage) -> Vec<u8> {
        let layer = stage.sublayer(&SublayerId::root()).unwrap();
        record(&Message::Snapshot {
            doc: root(),
            version: layer.version(),
            data: layer.export_snapshot().unwrap(),
        })
    }

    fn record(msg: &Message) -> Vec<u8> {
        encode_record(&msg.encode(), MAX_RECORD).unwrap()
    }

    fn header(doc: &str, client: &str, version: u32) -> Vec<u8> {
        let header = LogHeader {
            format: LOG_FORMAT.to_owned(),
            version,
            doc: doc.to_owned(),
            client: client.to_owned(),
            generation: new_generation(),
        };
        encode_record(&serde_json::to_vec(&header).unwrap(), MAX_HEADER).unwrap()
    }

    /// `client`'s log of `root`, holding `records`.
    fn write_log(dir: &Path, client: &str, records: &[Vec<u8>]) -> PathBuf {
        let path = dir.join(UPDATES).join("root").join(format!("{client}.log"));
        let mut bytes = header("root", client, LOG_VERSION);
        for r in records {
            bytes.extend_from_slice(r);
        }
        // Rewritten as an owner rewrites its log: a new file in its place.
        let tmp = path.with_extension("tmp-test");
        fs::write(&tmp, bytes).unwrap();
        fs::rename(&tmp, &path).unwrap();
        path
    }

    fn read_folder(dir: &Path) -> (Stage, Result<LogsRead, SyncError>) {
        let mut stage = client(dir);
        let read = read_logs(dir, &mut stage, None, None);
        (stage, read)
    }

    /// The race of a takeover (spec 4.7): the reader reads `a`'s log, then
    /// `a` rewrites it with the departed `x`'s edits and deletes `x`'s log,
    /// which the reader listed but finds gone. Nothing claims `x`'s edits
    /// (nobody else had read them), so only reading again finds them in
    /// `a`'s new log. A reader that took the gone log as nothing to read
    /// returned the project without them, and said nothing.
    #[test]
    fn a_log_taken_over_while_it_is_read_is_read_from_where_its_edits_went() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = project(tmp.path());
        let mut a = client(&dir);
        let base = version(&a);
        set(&mut a, "mine", 1.0);
        let a_log = write_log(&dir, "a", &[updates(&a, &base)]);
        let mut x = client(&dir);
        set(&mut x, "departed", 2.0);
        let x_log = write_log(&dir, "x", &[updates(&x, &base)]);
        // `a` takes `x`'s log over: one snapshot of both, then `x.log` goes.
        a.import_updates(
            &SublayerId::root(),
            &x.sublayer(&SublayerId::root())
                .unwrap()
                .export_snapshot()
                .unwrap(),
        )
        .unwrap();
        let taken_over = snapshot(&a);
        let done = Rc::new(Cell::new(false));
        let once = done.clone();
        seam::set_after_log(move |path| {
            if path.ends_with("a.log") && !once.get() {
                once.set(true);
                let project = path.parent().unwrap().parent().unwrap().parent().unwrap();
                write_log(project, "a", std::slice::from_ref(&taken_over));
                fs::remove_file(path.with_file_name("x.log")).unwrap();
            }
        });
        let (stage, read) = read_folder(&dir);
        seam::clear();
        assert!(done.get(), "the takeover happened during the read");
        assert!(!x_log.exists() && a_log.exists());
        let read = read.unwrap();
        assert!(read.incomplete.is_empty(), "{read:?}");
        assert_eq!(value(&stage, "mine"), Some(Value::Float(1.0)));
        assert_eq!(value(&stage, "departed"), Some(Value::Float(2.0)));
    }

    /// A log of a newer format (a newer BAE wrote it) holds edits this build
    /// cannot read: reading a document it is a log of fails, saying which
    /// log, rather than leaving them out. One of a document not read (a
    /// branch, without the history to list it) does not matter.
    #[test]
    fn a_newer_log_of_a_document_read_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = project(tmp.path());
        let branch = format!("{}{}/root", DocKey::BRANCH_PREFIX, "0".repeat(32));
        let branch_dir = dir.join(UPDATES).join(&branch);
        fs::create_dir_all(&branch_dir).unwrap();
        fs::write(
            branch_dir.join("z.log"),
            header(&branch, "z", LOG_VERSION + 1),
        )
        .unwrap();
        let (_, read) = read_folder(&dir);
        assert!(read.is_ok(), "{read:?}");

        let newer = dir.join(UPDATES).join("root").join("z.log");
        fs::write(&newer, header("root", "z", LOG_VERSION + 1)).unwrap();
        let (_, read) = read_folder(&dir);
        match read {
            Err(SyncError::NewerLog { path, version }) => {
                assert_eq!(path, newer);
                assert_eq!(version, u64::from(LOG_VERSION) + 1);
            }
            other => panic!("{other:?}"),
        }
    }

    /// A log whose first record is not a header and a base snapshot that
    /// does not decode are skipped once they are found so a second time
    /// (links skip them too); the rest is read.
    #[test]
    fn damaged_files_are_skipped_and_the_rest_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = project(tmp.path());
        let mut a = client(&dir);
        let base = version(&a);
        set(&mut a, "mine", 1.0);
        write_log(&dir, "a", &[updates(&a, &base)]);
        let damaged_log = dir.join(UPDATES).join("root").join("y.log");
        fs::write(&damaged_log, b"not a log at all").unwrap();
        let damaged_base = dir.join(SUBLAYERS).join("extra.loro");
        fs::write(&damaged_base, b"not a snapshot").unwrap();
        let (stage, read) = read_folder(&dir);
        let read = read.unwrap();
        assert_eq!(read.skipped, vec![damaged_base, damaged_log]);
        assert_eq!(value(&stage, "mine"), Some(Value::Float(1.0)));
    }

    /// A record whose writer had read ops that no file holds any more (the
    /// log they were in was deleted after it read them): the document gets
    /// all the folder has, and is listed as incomplete.
    #[test]
    fn edits_no_file_holds_leave_the_document_incomplete() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = project(tmp.path());
        let mut a = client(&dir);
        let base = version(&a);
        set(&mut a, "lost", 1.0);
        let lost = version(&a);
        set(&mut a, "kept", 2.0);
        // Only the second edit is in a file.
        write_log(&dir, "a", &[updates(&a, &lost)]);
        let (stage, read) = read_folder(&dir);
        let read = read.unwrap();
        assert_eq!(read.incomplete, vec![root()]);
        assert_eq!(value(&stage, "lost"), None);
        assert!(version(&stage).includes_vv(&base));
    }

    /// A folder whose records keep claiming ops the reader has not found
    /// yet, read after read (each time `a`'s log is read, `b` appends to its
    /// own, which is read next, a record whose first edit is in no file
    /// yet): no consistent state within the reads allowed, an error that
    /// says to try again. Records appended to a log already read in a pass
    /// do not count: the state read is consistent without them.
    #[test]
    fn a_folder_that_keeps_changing_is_busy() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = project(tmp.path());
        let mut a = client(&dir);
        let base = version(&a);
        set(&mut a, "first", 1.0);
        write_log(&dir, "a", &[updates(&a, &base)]);
        let b_log = write_log(&dir, "b", &[]);
        let writer = Rc::new(std::cell::RefCell::new(client(&dir)));
        let w = writer.clone();
        let appended = Rc::new(Cell::new(0));
        let count = appended.clone();
        seam::set_after_log(move |path| {
            if !path.ends_with("a.log") {
                return;
            }
            let mut b = w.borrow_mut();
            set(&mut b, "skipped", 1.0);
            let since = version(&b);
            set(&mut b, "claimed", 2.0);
            let bytes = updates(&b, &since);
            OpenOptions::new()
                .append(true)
                .open(path.with_file_name("b.log"))
                .unwrap()
                .write_all(&bytes)
                .unwrap();
            count.set(count.get() + 1);
        });
        let mut stage = client(&dir);
        let patience = Patience {
            passes: 4,
            time: Duration::from_secs(30),
            first_wait: Duration::from_millis(1),
        };
        let mut targets = Targets {
            stage: &mut stage,
            history: None,
            lines: None,
        };
        let read = read_logs_with(Reader::new(&dir, None), &mut targets, patience);
        seam::clear();
        assert!(
            matches!(read, Err(SyncError::FolderBusy(ref p)) if *p == dir),
            "{read:?}"
        );
        assert_eq!(appended.get(), 4, "one append per read");
        assert!(b_log.exists());
    }

    /// A folder never shared (no `updates/`), a package file: nothing to
    /// merge, and nothing read.
    #[test]
    fn a_folder_never_shared_has_nothing_to_merge() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = project(tmp.path());
        fs::remove_dir_all(dir.join(UPDATES)).unwrap();
        let (_, read) = read_folder(&dir);
        assert_eq!(read.unwrap(), LogsRead::default());
        let file = tmp.path().join("Film.baez");
        fs::write(&file, b"zip").unwrap();
        let mut stage = Stage::new();
        assert_eq!(
            read_logs(&file, &mut stage, None, None).unwrap(),
            LogsRead::default()
        );
    }
}

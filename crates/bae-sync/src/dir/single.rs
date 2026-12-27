//! Projects that are one file (spec 4.10): the logs, locks and presence of
//! those who have it open are in its team folder, a hidden folder next to it
//! ([`bae_model::project::team_folder`]), and the base snapshots are the
//! ones in the file. The folder is there only while somebody has the project
//! open: the last one to close it puts what its logs hold into the file and
//! removes it ([`fold`]), so a project that nobody has open is just its
//! file: a copy of it is all of it, and an older copy put in its place is
//! what opens. A folder left by a crash is read by the next one to open it.

use super::*;

use bae_blocks::FOLDER;
use bae_model::project::{
    Inode, ProjectDocs, SavingLock, TEAM_SUFFIX, WriteJob, clear_read_only, file_id, files_not_in,
    find_project, folder_of, hide_folder, inode_of, team_folder,
};
use bae_model::{BaezAsset, BlockName, OpenOptions as ProjectOpenOptions, Project, Stage};

use crate::history::{HISTORY_FILE, History};
use crate::lines::{BRANCHES_DIR, Lines};
use crate::transport::FileNotes;

/// Names the project a team folder is of ([`file_id`]).
const ID_FILE: &str = "project-id";
/// End of the name of a team folder being removed.
const DONE: &str = ".done-";

/// Where a project is ([`place`]).
#[derive(Debug)]
pub(super) struct Place {
    /// The folder with `updates/` and `presence/`: the project's own, or the
    /// team folder of one that is a file.
    pub root: PathBuf,
    /// The project's file (`None`: it is a folder itself, or there is nothing
    /// there).
    pub file: Option<PathBuf>,
    /// The file is not at the path asked for: it was renamed to this while its
    /// team folder kept the old name.
    pub renamed: bool,
}

/// Where the project at `project` is.
///
/// A file somebody renamed in the Finder or Explorer while it was open, or
/// after BAE ended without closing it, is still the project of the team folder
/// named after its old name: the folder says which project it is of. (Only
/// while nothing is at the old name: a copy of a project has the same ID, and
/// the folder is the original's.)
pub(super) fn place(project: &Path) -> Place {
    if project.is_file() {
        return Place {
            root: team_folder_of(project),
            file: Some(project.to_owned()),
            renamed: false,
        };
    }
    let team = team_folder(project);
    if !project.exists()
        && let Some(id) = noted_id(&team)
        && let Some(file) = find_project(folder_of(project), Some(&id), None)
    {
        return Place {
            root: team,
            file: Some(file),
            renamed: true,
        };
    }
    Place {
        root: project.to_owned(),
        file: None,
        renamed: false,
    }
}

/// The team folder of the project file `file`: the one named after it, or, if
/// there is none, the one named after what it was called before.
fn team_folder_of(file: &Path) -> PathBuf {
    let own = team_folder(file);
    if own.is_dir() {
        return own;
    }
    let old = || {
        let id = file_id(file)?;
        let entries = fs::read_dir(folder_of(file)).ok()?;
        entries.flatten().map(|e| e.path()).find(|folder| {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with('.')
                && name.contains(TEAM_SUFFIX)
                && !name.contains(DONE)
                && noted_id(folder).as_deref() == Some(&*id)
                && !is_of_another_file(folder)
        })
    };
    old().unwrap_or(own)
}

/// The file the team folder `folder` is named after is there.
fn is_of_another_file(folder: &Path) -> bool {
    let entries = fs::read_dir(folder_of(folder));
    entries.into_iter().flatten().flatten().any(|e| {
        let file = e.path();
        team_folder(&file) == *folder && file.is_file()
    })
}

/// The project a team folder is of. One being written reads as empty for a
/// moment: not noted yet.
fn noted_id(root: &Path) -> Option<String> {
    let id = fs::read_to_string(root.join(ID_FILE)).ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

/// A project file marked read-only is not edited (edits could never get into
/// it), even where its folder can be written.
pub(super) fn is_read_only(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|m| m.permissions().readonly())
}

/// The base snapshots of a project that is one file, followed by a
/// [`DirTransport`].
#[derive(Debug)]
pub(super) struct FileBase {
    pub path: PathBuf,
    /// The project it is. `None`: its file has no ID yet (an earlier version
    /// wrote it); somebody's next save gives it one.
    id: Option<String>,
    inode: Option<Inode>,
    /// Where to note the ID: we may write there.
    note_in: Option<PathBuf>,
    /// `(len, mtime)` when last read.
    pub seen: Option<(u64, Option<SystemTime>)>,
    /// The version of each document in the file when last read.
    pub versions: BTreeMap<DocKey, VersionVector>,
    /// Polls in a row that did not find the file.
    missing: u32,
    /// What the link tells about the file.
    pub notes: FileNotes,
}

/// Polls that must miss the file before it counts as moved: one being
/// replaced on a share may be missing for a moment.
const MISSED: u32 = 2;

impl FileBase {
    /// Makes the team folder of the project file at `place` ready to be
    /// written in (`write`), or only looks at it. The folder to use is
    /// `place.root` afterwards.
    pub fn open(place: &mut Place, write: bool) -> Result<Self, SyncError> {
        let path = place.file.clone().expect("a file");
        if write && is_read_only(&path) {
            return Err(SyncError::io(&path)(io::ErrorKind::PermissionDenied.into()));
        }
        let id = file_id(&path);
        let mut notes = FileNotes::default();
        if place.renamed {
            notes.moved_to = Some(path.clone());
        }
        if write {
            let own = team_folder(&path);
            restore_interrupted(&path, &own);
            if let Some(id) = &id {
                // Edits of another project that was at this path when BAE
                // ended without closing it: not this one's. Out of the way,
                // and back in place when that project is.
                let aside = |id: &str| {
                    let id: String = id.chars().take(8).collect();
                    let mut name = own.file_name().unwrap_or_default().to_owned();
                    name.push(format!("-{id}"));
                    own.with_file_name(name)
                };
                if place.root == own
                    && let Some(other) = noted_id(&own).filter(|other| other != id)
                {
                    let aside = aside(&other);
                    fs::rename(&own, &aside).map_err(SyncError::io(&own))?;
                    notes.set_aside = Some(aside);
                    place.root = team_folder_of(&path);
                }
                if !own.exists() {
                    let _ = fs::rename(aside(id), &own);
                }
            }
            if own.is_dir() {
                place.root = own;
            } else if place.root != own && !in_use(&place.root) {
                // Nobody works in it under the old name.
                if fs::rename(&place.root, &own).is_ok() {
                    place.root = own;
                }
            }
            make_dir(&place.root)?;
            hide_folder(&place.root);
        }
        let base = FileBase {
            inode: inode_of(&path),
            path,
            id,
            note_in: write.then(|| place.root.clone()),
            seen: None,
            versions: BTreeMap::new(),
            missing: 0,
            notes,
        };
        base.note_id()?;
        Ok(base)
    }

    /// Notes in the team folder which project it is of.
    fn note_id(&self) -> Result<(), SyncError> {
        let (Some(root), Some(id)) = (&self.note_in, &self.id) else {
            return Ok(());
        };
        if noted_id(root).is_some() {
            return Ok(());
        }
        let (file, tmp) = (
            root.join(ID_FILE),
            root.join(format!("{ID_FILE}{TMP_MARK}{}", new_generation())),
        );
        fs::write(&tmp, id)
            .and_then(|()| fs::rename(&tmp, &file))
            .map_err(SyncError::io(&file))
    }

    /// The file is where it was, or was found under its new name. `Ok(None)`:
    /// not to be seen right now. An error once it is gone.
    pub fn look(&mut self) -> Result<Option<(u64, Option<SystemTime>)>, SyncError> {
        match fs::metadata(&self.path) {
            Ok(meta) => {
                self.missing = 0;
                Ok(Some((meta.len(), meta.modified().ok())))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.missing += 1;
                if self.missing < MISSED {
                    return Ok(None);
                }
                let folder = folder_of(&self.path);
                match find_project(folder, self.id.as_deref(), self.inode) {
                    Some(now) => {
                        self.path = now.clone();
                        self.notes.moved_to = Some(now);
                        self.missing = 0;
                        self.look()
                    }
                    None => Err(SyncError::io(&self.path)(e)),
                }
            }
            Err(e) => Err(SyncError::io(&self.path)(e)),
        }
    }

    /// The file is gone, and was not found under another name.
    pub fn is_gone(&self) -> bool {
        self.missing >= MISSED
    }

    /// The documents in the file that a link reads, if it is still the
    /// project it was.
    pub fn read(&mut self) -> Result<Vec<(DocKey, VersionVector, Vec<u8>)>, SyncError> {
        let mut docs = ProjectDocs::open(&self.path).map_err(|e| file_error(&self.path, e))?;
        match (&self.id, docs.id()) {
            (Some(ours), Some(now)) if *ours != now => {
                return Err(SyncError::io(&self.path)(io::Error::other(
                    "the file is another project by now",
                )));
            }
            (None, Some(now)) => {
                self.id = Some(now);
                self.note_id()?;
            }
            _ => {}
        }
        // A save puts another file in its place.
        self.inode = inode_of(&self.path);
        let docs = read_docs(&self.path, &mut docs)?;
        self.versions = docs
            .iter()
            .map(|(doc, version, _)| (doc.clone(), version.clone()))
            .collect();
        Ok(docs)
    }
}

/// Every document in the project file `docs`, with its version.
pub(super) fn read_docs(
    path: &Path,
    docs: &mut ProjectDocs,
) -> Result<Vec<(DocKey, VersionVector, Vec<u8>)>, SyncError> {
    let mut out = Vec::new();
    for name in docs.names() {
        let Some(doc) = document_of(&name) else {
            continue;
        };
        let Some(bytes) = docs.read(&name).map_err(|e| file_error(path, e))? else {
            continue;
        };
        if let Ok(meta) = LoroDoc::decode_import_blob_meta(&bytes, false) {
            out.push((doc, meta.partial_end_vv, bytes));
        }
    }
    Ok(out)
}

/// The document stored under `name` in a project (`history.loro`,
/// `sublayers/root.loro`).
pub fn document_of(name: &str) -> Option<DocKey> {
    if name == HISTORY_FILE {
        return Some(DocKey::History);
    }
    let name = name.strip_suffix(".loro")?;
    if let Some(id) = name
        .strip_prefix(SUBLAYERS)
        .and_then(|n| n.strip_prefix('/'))
    {
        return DocKey::parse(id)
            .ok()
            .filter(|d| matches!(d, DocKey::Sublayer(_)));
    }
    let branch = name.strip_prefix(BRANCHES_DIR)?.strip_prefix('/')?;
    DocKey::parse(&format!("{}{branch}", DocKey::BRANCH_PREFIX))
        .ok()
        .filter(|d| matches!(d, DocKey::Branch(_)))
}

pub(crate) fn file_error(path: &Path, e: bae_model::ProjectError) -> SyncError {
    match e {
        bae_model::ProjectError::Io { path, source } => SyncError::Io { path, source },
        bae_model::ProjectError::Model(e) => SyncError::Model(e),
        e => SyncError::io(path)(io::Error::other(e.to_string())),
    }
}

/// A team folder that was being removed when the process ended goes back in
/// place: its edits are read again (most likely the file has them all).
///
/// What is left of one without a file in it is removed.
fn restore_interrupted(file: &Path, root: &Path) {
    for done in being_removed(file, root) {
        if holds_no_file(&done) {
            remove(&done);
        } else if !root.exists() {
            let _ = fs::rename(&done, root);
        }
    }
}

fn holds_no_file(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|entries| {
        entries.into_iter().all(|e| {
            e.is_ok_and(|e| e.file_type().is_ok_and(|t| t.is_dir()) && holds_no_file(&e.path()))
        })
    })
}

fn being_removed(file: &Path, root: &Path) -> Vec<PathBuf> {
    let mut prefix = root.file_name().unwrap_or_default().to_owned();
    prefix.push(DONE);
    let prefix = prefix.to_string_lossy().into_owned();
    let parent = file.parent().filter(|p| !p.as_os_str().is_empty());
    fs::read_dir(parent.unwrap_or(Path::new(".")))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .map(|e| e.path())
        .collect()
}

/// What [`fold`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folded {
    /// The project has no team folder.
    Nothing,
    /// Somebody has the project open: the last of them does it. Also when a
    /// computer that had it open crashed less than about a minute ago: try
    /// again later.
    Open,
    /// The folder stays: something in it is not in the file.
    Kept(Kept),
    /// The file has every edit and the folder is gone. `written`: the file
    /// lacked some.
    Done { written: bool },
}

/// Why a team folder stays ([`Folded::Kept`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// The project's file is not there, or it is another project by now.
    NoFile,
    /// Some edits cannot be read (a damaged log, one of a newer version of
    /// BAE); the file has all the others.
    Unreadable,
    /// Footage or fonts that the file lacks (the folder was the project
    /// itself before somebody made it a file).
    Footage,
}

/// [`fold_with`], however long it takes.
pub fn fold(file: &Path) -> Result<Folded, SyncError> {
    fold_with(file, WriteJob::default())
}

/// Puts the edits in the team folder of the project file `file` into the
/// file and removes the folder, unless somebody has the project open, this
/// process included. For whoever closed it last, once the link is closed.
/// Blocks for as long as reading and writing the project takes: a file full
/// of footage may be copied as a whole. `job` reports how far that is and
/// stops it; the edits stay in the folder then.
///
/// The folder goes only if everything in it was read and is in the file.
///
/// Safe against somebody opening the project meanwhile: they read the file
/// (complete before the folder goes) and make the folder again; edits that
/// still get into the folder while it is put away are read once more after.
pub fn fold_with(file: &Path, job: WriteJob<'_>) -> Result<Folded, SyncError> {
    let place = place(file);
    let (root, file) = match &place.file {
        Some(file) => (place.root, file.as_path()),
        None => (team_folder(file), file),
    };
    if !root.is_dir() {
        return Ok(Folded::Nothing);
    }
    if !file.is_file()
        || matches!((file_id(file), noted_id(&root)), (Some(id), Some(noted)) if id != noted)
    {
        // The file is gone or another project's: nothing to put them into.
        return Ok(Folded::Kept(Kept::NoFile));
    }
    if in_use(&root) {
        return Ok(Folded::Open);
    }
    let read = logs(&root);
    let first = put_in_file(file, &root, job)?;
    if first.unreadable {
        return Ok(Folded::Kept(Kept::Unreadable));
    }
    if lacks_footage(&root, file)? {
        return Ok(Folded::Kept(Kept::Footage));
    }
    if in_use(&root) {
        return Ok(Folded::Open);
    }
    // A large file grows with every save; now nobody has it open. (If it
    // stays as it is, the next one tries again.)
    let _ = bae_model::project::tidy(file, job.progress, job.cancel);
    if in_use(&root) {
        return Ok(Folded::Open);
    }
    let Some(done) = put_out_of_the_way(file, &root) else {
        return Ok(Folded::Open);
    };
    let mut written = first.written;
    if logs(&done) != read {
        let again = put_in_file(file, &done, job);
        written |= again.as_ref().is_ok_and(|again| again.written);
        let kept = match again {
            Ok(again) if !again.unreadable => None,
            Ok(_) => Some(Ok(Folded::Kept(Kept::Unreadable))),
            Err(error) => Some(Err(error)),
        };
        if let Some(kept) = kept {
            let _ = fs::rename(&done, &root);
            return kept;
        }
    }
    remove(&done);
    Ok(Folded::Done { written })
}

/// Removes the team folder of the project file `file` with the edits `client`
/// made since the last save, which its user gave up. Only while they are
/// nobody else's: if somebody has the project open, or the folder holds
/// anything of others that is not in the file, this is [`fold_with`].
pub fn discard(file: &Path, client: &ClientId, job: WriteJob<'_>) -> Result<Folded, SyncError> {
    let place = place(file);
    let (root, base) = match &place.file {
        Some(file) => (place.root, Some(file.as_path())),
        None => (team_folder(file), None),
    };
    if !root.is_dir() {
        return Ok(Folded::Nothing);
    }
    if in_use(&root) {
        return Ok(Folded::Open);
    }
    let read = logs(&root);
    if others_unsaved(&root, base, client)? || lacks_footage(&root, base.unwrap_or(file))? {
        return fold_with(file, job);
    }
    if let Some(base) = base {
        put_blocks_in_file(base, &root, job)?;
    }
    let Some(done) = put_out_of_the_way(file, &root) else {
        return Ok(Folded::Open);
    };
    if logs(&done) != read {
        // Somebody opened it just now.
        let _ = fs::rename(&done, &root);
        return Ok(Folded::Open);
    }
    remove(&done);
    Ok(Folded::Done { written: false })
}

/// The blocks (pixels of photo documents) in the team folder `root` that the project needs and its
/// file does not have, in one file, and the originals of its documents, to be written with the
/// project. `stage`: the project as it
/// will be in the file; `all`: something else may need them, too (branches).
fn blocks_for(
    file: &Path,
    root: &Path,
    stage: &Stage,
    all: bool,
) -> Result<Option<Taken>, SyncError> {
    if bae_blocks::team_files(root).is_empty() {
        return Ok(None);
    }
    let needed: std::collections::HashSet<_> = bae_blocks::needed(stage).into_iter().collect();
    // (Not one of the files of blocks: whoever looks sees that nothing was added.)
    let to = root.join(format!("blocks{TMP_MARK}{}", new_generation()));
    let wanted = |name: &BlockName| all || needed.contains(name);
    let originals = bae_blocks::originals_in(stage, false);
    let wanted_original = |name: &str| all || originals.iter().any(|n| n == name);
    let originals = bae_blocks::originals_from_team(root, file, wanted_original);
    let originals = originals.map_err(SyncError::io(root))?;
    match bae_blocks::from_team(root, file, wanted, &to) {
        Ok(pack) => {
            let files: Vec<BaezAsset> = pack.into_iter().chain(originals).collect();
            Ok((!files.is_empty()).then_some(Taken { files, to }))
        }
        Err(e) => {
            let _ = fs::remove_file(&to);
            Err(SyncError::io(root)(e))
        }
    }
}

/// [`blocks_for`]: the file goes when it is written into the project's.
struct Taken {
    files: Vec<BaezAsset>,
    /// Those of blocks were put into this one.
    to: PathBuf,
}

impl Drop for Taken {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.to);
    }
}

/// Puts what others painted into the project file, as far as it says already where it is: their
/// blocks came after their edits had been saved. Nothing of the logs.
fn put_blocks_in_file(file: &Path, root: &Path, job: WriteJob<'_>) -> Result<(), SyncError> {
    if bae_blocks::team_files(root).is_empty() {
        return Ok(());
    }
    let options = ProjectOpenOptions {
        load_references: false,
    };
    let project = Project::open_with(file, &options).map_err(|e| file_error(file, e))?;
    if let Some(taken) = blocks_for(file, root, &project.stage, false)? {
        let contents = project.contents().also(taken.files.clone(), Vec::new());
        contents.write(file, job).map_err(|e| file_error(file, e))?;
    }
    Ok(())
}

/// Whether the logs of others than `client` in `root` hold (or may hold)
/// something the file lacks.
fn others_unsaved(root: &Path, file: Option<&Path>, client: &ClientId) -> Result<bool, SyncError> {
    let others = read::claims(root, Some(client))?;
    if others.unreadable {
        return Ok(true);
    }
    if others.claimed.is_empty() {
        return Ok(false);
    }
    let Some(file) = file else {
        return Ok(true);
    };
    let have = versions_in(file)?;
    Ok(!others
        .claimed
        .iter()
        .all(|(doc, claim)| have.get(doc).is_some_and(|v| v.includes_vv(claim))))
}

/// Footage or fonts in `root` that are not in the file. (Blocks are in files of other names there:
/// [`blocks_for`].)
fn lacks_footage(root: &Path, file: &Path) -> Result<bool, SyncError> {
    let missing = files_not_in(root, file).map_err(|e| file_error(root, e))?;
    Ok(missing
        .iter()
        .any(|name| !bae_blocks::is_of_documents(name)))
}

/// Removes a team folder that is out of the way. Nothing in it is needed any
/// more: if it does not go (Windows, while a virus scanner or an indexer has
/// a file in it open), whoever opens and closes the project next removes it.
fn remove(done: &Path) {
    let deadline = Instant::now() + LET_GO;
    clear_read_only(done);
    #[cfg(windows)]
    let mut checked_children = false;
    while let Err(e) = fs::remove_dir_all(done)
        && e.kind() != io::ErrorKind::NotFound
    {
        // SMB can refuse to unlink a read-only member of an upgraded
        // project even when the top-level folder itself is writable.
        #[cfg(windows)]
        if !checked_children {
            checked_children = true;
            clear_read_only_children(done);
            continue;
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Only visit the retired folder after removal failed. Never follow a
/// junction or a symbolic link out to the project's original footage.
#[cfg(windows)]
fn clear_read_only_children(dir: &Path) {
    use std::os::windows::fs::MetadataExt as _;
    const REPARSE_POINT: u32 = 0x400;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.file_attributes() & REPARSE_POINT != 0 {
            continue;
        }
        if meta.permissions().readonly() {
            clear_read_only(&entry.path());
        }
        if meta.is_dir() {
            clear_read_only_children(&entry.path());
        }
    }
}

/// How long something else may have a file in a folder open that is about to
/// be renamed or removed.
const LET_GO: Duration = Duration::from_secs(3);

/// Renames the team folder `root` of the project file `file` to one nobody
/// works in. `None`: refused, where somebody has a file in it open (Windows),
/// or saves into the project right now (the lock for that is in the folder).
fn put_out_of_the_way(file: &Path, root: &Path) -> Option<PathBuf> {
    // On Windows the folder cannot be renamed while we have the lock open, and
    // neither while somebody else has.
    let saving = (!cfg!(windows))
        .then(|| SavingLock::take(file, None))
        .flatten();
    if saving.is_none() && SavingLock::is_held(file) {
        return None;
    }
    let mut name = root.file_name().unwrap_or_default().to_owned();
    // Short: the name may be near the longest the share takes.
    name.push(format!("{DONE}{}", &new_generation()[..8]));
    let done = root.with_file_name(name);
    let deadline = Instant::now() + LET_GO;
    loop {
        match fs::rename(root, &done) {
            Ok(()) => return Some(done),
            // Somebody opening the project shows in its locks.
            Err(_) if cfg!(windows) && Instant::now() < deadline && !in_use(root) => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return None,
        }
    }
}

fn versions_in(file: &Path) -> Result<BTreeMap<DocKey, VersionVector>, SyncError> {
    let mut docs = ProjectDocs::open(file).map_err(|e| file_error(file, e))?;
    Ok(read_docs(file, &mut docs)?
        .into_iter()
        .map(|(doc, version, _)| (doc, version))
        .collect())
}

/// What [`put_in_file`] did.
struct InFile {
    /// The file lacked something.
    written: bool,
    /// Something in the folder cannot be read (what can is in the file).
    unreadable: bool,
}

/// Makes the project file hold every edit in the logs of `root` that can be
/// read.
fn put_in_file(file: &Path, root: &Path, job: WriteJob<'_>) -> Result<InFile, SyncError> {
    let claims = read::claims(root, None)?;
    let have = versions_in(file)?;
    let has_all = (claims.claimed.iter())
        .all(|(doc, claim)| have.get(doc).is_some_and(|v| v.includes_vv(claim)));
    if has_all {
        put_blocks_in_file(file, root, job)?;
        return Ok(InFile {
            written: false,
            unreadable: claims.unreadable,
        });
    }
    let options = ProjectOpenOptions {
        load_references: false,
    };
    let mut project = Project::open_with(file, &options).map_err(|e| file_error(file, e))?;
    let mut history = History::load(file)?;
    let mut lines = Lines::load(file, &history, &mut project.stage)?;
    let read = read::read_all_of(
        root,
        &mut project.stage,
        Some(&mut history),
        Some(&mut lines),
    )?;
    let written = read.records > 0 || !read.added_sublayers.is_empty();
    if written {
        let side = lines.side_docs(&history, &crate::branch::Line::Main, &project.stage);
        let branches = !side.docs.is_empty();
        let taken = blocks_for(file, root, &project.stage, branches)?;
        let files = taken.as_ref().map(|taken| taken.files.clone());
        project
            .contents()
            .with_side_docs(side)
            .also(files.unwrap_or_default(), Vec::new())
            .write(file, job)
            .map_err(|e| file_error(file, e))?;
    }
    // Not `incomplete`: ops no file has are lost to everyone, keeping the
    // folder brings nothing back.
    let unreadable = claims.unreadable || !read.skipped.is_empty() || !read.not_added.is_empty();
    Ok(InFile {
        written,
        unreadable,
    })
}

/// The logs in `root`, by their place in it, with length and time; and the files of blocks.
fn logs(root: &Path) -> BTreeMap<(String, String), (u64, Option<SystemTime>)> {
    let logs = walk(&root.join(UPDATES), LOG_EXT)
        .into_iter()
        .filter_map(|(doc, owner, path)| {
            let meta = fs::metadata(path).ok()?;
            Some(((doc, owner), (meta.len(), meta.modified().ok())))
        });
    let blocks = bae_blocks::team_files(root).into_iter();
    let blocks = blocks.map(|(name, len, time)| ((FOLDER.to_owned(), name), (len, time)));
    logs.chain(blocks).collect()
}

/// Whether somebody has the project at `project` open, this process included.
/// Blocks (a few round trips to the file server).
pub fn is_open(project: &Path) -> bool {
    let Place { root, .. } = place(project);
    root.join(UPDATES).is_dir() && in_use(&root)
}

/// Whether somebody has the project of the team folder `root` open: a lock is
/// held, or there is a fresh heartbeat (locks do not work on every share).
fn in_use(root: &Path) -> bool {
    let updates = root.join(UPDATES);
    for entry in fs::read_dir(&updates).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != LOCK_EXT) {
            continue;
        }
        let Ok(file) = File::open(&path) else {
            return true;
        };
        match file.try_lock_shared() {
            // Let go again right away: whoever opens the project waits for a
            // moment for its lock.
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return true,
            Err(fs::TryLockError::Error(_)) => {}
        }
    }
    let probe = updates.join(format!("fold{TMP_MARK}{}", new_generation()));
    let now = fs::write(&probe, b"clock")
        .and_then(|()| fs::metadata(&probe)?.modified())
        .unwrap_or_else(|_| SystemTime::now());
    let _ = fs::remove_file(&probe);
    fs::read_dir(root.join(PRESENCE))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == PRESENCE_EXT))
        .any(|e| {
            let Some(age) = file_age(&e.path(), now) else {
                return false;
            };
            // From the share: this computer may still have the one before, of
            // somebody who closed the project just now.
            let mut bytes = Vec::new();
            let read = bae_model::durable::open_uncached(&e.path())
                .and_then(|mut f| f.read_to_end(&mut bytes));
            if read.is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
                return false;
            }
            let (records, _) = parse_records(&bytes);
            match records.first().and_then(|p| Message::decode(p).ok()) {
                Some(Message::Presence { state: None, .. }) => false,
                Some(Message::Presence { ttl_ms, .. }) => {
                    age <= Duration::from_millis(u64::from(ttl_ms)) * 2
                }
                // Being written.
                _ => age <= Duration::from_secs(60),
            }
        })
}

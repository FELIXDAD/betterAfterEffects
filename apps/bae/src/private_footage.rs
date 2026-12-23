//! Footage imported from this computer's own disk into a project that others
//! edit too: they see colour bars for it. The one who imported it is told so
//! at once, in the status bar, with a link that copies it next to the project
//! (`Footage`) and points the project at the copy. A `.baez` takes its footage
//! in by itself ([`Document::save_new_footage`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;

use bae_model::{AssetFile, Change, PrimPath, PrimType, Stage};
use bae_package::{AssetLocator, PackageError, Relink};
use bae_ui::action::Invocation;
use bae_ui::tr;

use crate::document::{Document, Outcome};
use crate::ui::NoticeAction;

/// Copies the footage in `items` next to the project.
pub const COPY: &str = "app.copy_to_project_folder";
/// Stops that.
pub const CANCEL: &str = "app.copy_to_project_folder.cancel";

/// The folder next to the project the copies go to.
const FOLDER: &str = "Footage";

pub const ONE: &str = "This file is only on your computer: the others cannot see it. Put it into the shared folder of the project and relink it.";
pub const SEVERAL: &str = "{n} files are only on your computer: the others cannot see them. Put them into the shared folder of the project and relink them.";
pub const COPY_LABEL: &str = "Copy to Project Folder";
pub const COPYING: &str = "Copying to the project folder… {percent}%";
pub const COPIED: &str = "Copied to “{folder}” next to the project: the others can see it now.";
pub const FAILED: &str = "The footage was not copied to the project folder: {error}";

type Wake = Arc<dyn Fn() + Send + Sync>;

/// What is looked at or copied for the open project.
#[derive(Default)]
pub struct PrivateFootage {
    looking: Vec<(PathBuf, mpsc::Receiver<Vec<PrimPath>>)>,
    copying: Option<Copying>,
}

struct Copying {
    project: PathBuf,
    /// What the project had for each when the copy began.
    from: Vec<(PrimPath, AssetFile)>,
    result: mpsc::Receiver<Result<Vec<Relink>, PackageError>>,
    stop: Arc<AtomicBool>,
    percent: Arc<AtomicU64>,
}

impl Drop for Copying {
    /// The copy stops, and takes away what is half there.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for PrivateFootage {
    fn drop(&mut self) {
        if let Some(copying) = &self.copying {
            copying.stop.store(true, Ordering::Relaxed);
            // BAE ends: not before that is taken away, unless a share hangs.
            let wait = std::time::Duration::from_secs(2);
            let _ = copying.result.recv_timeout(wait);
        }
    }
}

/// What to tell the user.
pub struct Said {
    pub text: String,
    pub action: Option<NoticeAction>,
    /// It goes on: told again as long as it does.
    pub goes_on: bool,
}

impl PrivateFootage {
    /// The project's revision before a command, for [`PrivateFootage::ran`].
    pub fn before(doc: &Document) -> u64 {
        let revision = doc.stage().revision();
        // (The stage keeps what changes from the first time it is asked.)
        let _ = doc.stage().changes_since(revision);
        revision
    }

    /// A command of the user's ran, from `revision` on: footage it brought in
    /// is looked at in the background (it asks the disk).
    pub fn ran(&mut self, doc: &Document, command: &str, revision: u64, wake: Wake) {
        use bae_ui::action::ids::{REDO, UNDO};
        if matches!(command, UNDO | REDO) || doc.read_only() {
            return;
        }
        let Some((project, together)) = shared(doc) else {
            return;
        };
        let files = brought(doc.stage(), revision);
        if files.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (place, project) = (project.clone(), project);
        let spawned = std::thread::Builder::new()
            .name("bae-private-footage".into())
            .spawn(move || {
                // Somebody else is here, or was: where they are the project
                // is on a share.
                let seen = together || crate::collab::on_network_volume(&place);
                let folder = place.parent().map(whole);
                let private = |path: &Path| {
                    let inside = folder.as_ref().is_some_and(|f| whole(path).starts_with(f));
                    !inside && path.is_file() && !crate::collab::on_network_volume(path)
                };
                let items = files.into_iter().filter(|(_, path)| seen && private(path));
                let _ = tx.send(items.map(|(item, _)| item).collect());
                wake();
            });
        match spawned {
            Ok(_) => self.looking.push((project, rx)),
            Err(error) => tracing::warn!("footage only this computer has: {error}"),
        }
    }

    /// [`COPY`].
    pub fn copy(&mut self, doc: &Document, items: &[PrimPath], wake: Wake) {
        let Some(project) = doc.location().map(Path::to_owned) else {
            return;
        };
        let file = |item: &PrimPath| {
            let file = AssetFile::from_prim(&doc.stage().prim(item)?)?;
            Some((item.clone(), file))
        };
        let from: Vec<_> = items.iter().filter_map(file).collect();
        let Some(folder) = project.parent().map(|p| p.join(FOLDER)) else {
            return;
        };
        if from.is_empty() || self.copying.is_some() {
            return;
        }
        let (tx, result) = mpsc::channel();
        let (stop, percent) = (Arc::new(AtomicBool::new(false)), Arc::default());
        let items: Vec<_> = from.iter().map(|(item, _)| item.clone()).collect();
        let stage = doc.stage().snapshot_reader();
        let work = {
            let (stop, percent, place) = (stop.clone(), Arc::clone(&percent), project.clone());
            let wake = wake.clone();
            move || {
                let stage = stage().map_err(|e| PackageError::Unsupported(e.to_string()))?;
                let locator = AssetLocator::for_location(Some(&place), Vec::new())?;
                let progress = |done: u64, total: u64| {
                    let now = done * 100 / total.max(1);
                    if AtomicU64::swap(&percent, now, Ordering::Relaxed) != now {
                        wake();
                    }
                };
                let stopped = || stop.load(Ordering::Relaxed);
                bae_package::copy_into(&stage, &locator, &items, &folder, &progress, &stopped)
            }
        };
        let spawned = std::thread::Builder::new()
            .name("bae-copy-footage".into())
            .spawn(move || {
                let _ = tx.send(work());
                wake();
            });
        match spawned {
            Ok(_) => {
                self.copying = Some(Copying {
                    project,
                    from,
                    result,
                    stop,
                    percent,
                });
            }
            Err(error) => tracing::warn!("copying footage: {error}"),
        }
    }

    /// [`CANCEL`].
    pub fn cancel(&mut self) {
        self.copying = None;
    }

    /// What there is to say now, also with a copy that is done pointed at. For
    /// every turn of the event loop; does not block.
    pub fn poll(&mut self, doc: &mut Document) -> Option<Said> {
        let here = |project: &Path| doc.location() == Some(project);
        if self.copying.as_ref().is_some_and(|c| !here(&c.project)) {
            self.copying = None;
        }
        self.looking.retain(|(project, _)| here(project));
        if let Some(copying) = &self.copying {
            let result = match copying.result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    let percent = copying.percent.load(Ordering::Relaxed);
                    return Some(Said {
                        text: tr(COPYING).replace("{percent}", &percent.to_string()),
                        action: Some(NoticeAction {
                            label: tr("Cancel").to_owned(),
                            invocation: Invocation::new(CANCEL),
                        }),
                        goes_on: true,
                    });
                }
                Err(error) => Err(PackageError::Unsupported(error.to_string())),
            };
            let from = std::mem::take(&mut self.copying.as_mut()?.from);
            self.copying = None;
            let done = result
                .map_err(|e| e.to_string())
                .and_then(|relinks| point_at(doc, &from, relinks));
            return Some(Said {
                text: match done {
                    Ok(()) => tr(COPIED).replace("{folder}", FOLDER),
                    Err(error) => tr(FAILED).replace("{error}", &error),
                },
                action: None,
                goes_on: false,
            });
        }
        let mut items = Vec::new();
        self.looking.retain(|(_, rx)| match rx.try_recv() {
            Ok(private) => {
                items.extend(private);
                false
            }
            Err(error) => error == mpsc::TryRecvError::Empty,
        });
        if items.is_empty() {
            return None;
        }
        Some(Said {
            text: match items.len() {
                1 => tr(ONE).to_owned(),
                n => tr(SEVERAL).replace("{n}", &n.to_string()),
            },
            action: Some(NoticeAction {
                label: tr(COPY_LABEL).to_owned(),
                invocation: Invocation::with_params(COPY, serde_json::json!({ "items": items })),
            }),
            goes_on: false,
        })
    }
}

/// The open project if it says where its footage is and others may have it
/// open too, and whether some do now.
fn shared(doc: &Document) -> Option<(PathBuf, bool)> {
    let project = doc.location()?;
    let baez = bae_model::project::is_baez(project);
    if baez || !crate::collab::is_team_project(project) {
        return None;
    }
    let here = doc.sharing()?.others_here();
    // Whoever edited it with a name of their own.
    let others = || {
        let versions = doc.versions().lock();
        let names = versions.names();
        names
            .keys()
            .any(|who| who != doc.author() && !who.is_agent())
    };
    (here || others()).then(|| (project.to_owned(), here))
}

/// Footage whose file was set since `revision`, and where it is.
fn brought(stage: &Stage, revision: u64) -> Vec<(PrimPath, PathBuf)> {
    let mut out: Vec<(PrimPath, PathBuf)> = Vec::new();
    for change in stage
        .changes_since(revision)
        .into_iter()
        .flatten()
        .flat_map(|event| &event.changes)
    {
        let path = match change {
            Change::AttrChanged { path, attr, .. } if attr == bae_model::asset::attrs::ORIGINAL => {
                path
            }
            Change::PrimCreated { path } => path,
            _ => continue,
        };
        if out.iter().any(|(p, _)| p == path) {
            continue;
        }
        let asset = stage.prim(path).filter(|p| p.is_a(&PrimType::ASSET));
        let file = asset.and_then(|p| AssetFile::from_prim(&p));
        if let Some(file) = file.filter(|f| bae_model::asset::is_absolute(&f.original)) {
            out.push((path.clone(), PathBuf::from(file.original)));
        }
    }
    out
}

/// The project at the copies, except what got another file meanwhile.
fn point_at(
    doc: &mut Document,
    from: &[(PrimPath, AssetFile)],
    relinks: Vec<Relink>,
) -> Result<(), String> {
    let stage = doc.stage();
    let as_it_was = |relink: &Relink| {
        let now = stage.prim(&relink.path);
        let now = now.and_then(|p| AssetFile::from_prim(&p));
        let was = from.iter().find(|(path, _)| *path == relink.path);
        now.zip(was)
            .is_some_and(|(now, (_, was))| now.original == was.original)
    };
    let relinks: Vec<Relink> = relinks.into_iter().filter(as_it_was).collect();
    if relinks.is_empty() {
        return Ok(());
    }
    let params = serde_json::json!({ "assets": relinks });
    match doc.run(&Invocation::with_params("asset.set_files", params)) {
        Outcome::Failed(error) => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// `path` as the disk has it.
fn whole(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn wake() -> Wake {
        Arc::new(|| {})
    }

    fn set_file(doc: &mut Document, item: &str, file: &Path) -> u64 {
        let before = PrivateFootage::before(doc);
        let run = |doc: &mut Document, id: &str, params| {
            let outcome = doc.run(&Invocation::with_params(id.to_owned(), params));
            assert!(matches!(outcome, Outcome::Changed), "{id}: {outcome:?}");
        };
        let path = PrimPath::new(item).unwrap();
        if !doc.stage().has_prim(&path) {
            let params = serde_json::json!({"path": item, "prim_type": "Asset"});
            run(doc, "prim.create", params);
        }
        let file = AssetFile::from_path(file, None, false).unwrap();
        run(
            doc,
            "asset.set_file",
            serde_json::json!({"path": item, "file": file}),
        );
        before
    }

    /// Polls until something is said, or nothing is looked at or copied any
    /// more; not what is said while a copy goes on.
    fn said(footage: &mut PrivateFootage, doc: &mut Document) -> Option<Said> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match footage.poll(doc) {
                Some(said) if !said.goes_on => return Some(said),
                None if footage.looking.is_empty() && footage.copying.is_none() => return None,
                _ => {}
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn original(doc: &Document, item: &str) -> PathBuf {
        let prim = doc.stage().prim(&PrimPath::new(item).unwrap()).unwrap();
        PathBuf::from(AssetFile::from_prim(&prim).unwrap().original)
    }

    /// Alone nothing is said. With somebody else in the project, footage from
    /// elsewhere on this computer is told of, copied next to the project, and
    /// pointed at there, for the other one too; what is next to the project
    /// is not told of.
    #[test]
    fn footage_only_this_computer_has_is_told_and_copied() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let project = root.join("share/Film.bae");
        let file = |name: &str, bytes: &[u8]| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let mine = file("mine/a.png", b"mine");
        let another = file("mine/other/a.png", b"another");
        let shared = file("share/plates/b.png", b"shared");
        Document::new(None).save_as(&project).unwrap();
        let app = crate::acceptance::build_app();
        let open = |name: &str| {
            let mut doc = Document::new(None);
            doc.add_module_commands(&app);
            doc.open(&project).unwrap();
            let client = bae_sync::ClientId::new(name).unwrap();
            crate::collab::join_team(&mut doc, client, wake()).unwrap();
            doc
        };
        let mut alice = open("alice");
        let mut footage = PrivateFootage::default();
        let before = set_file(&mut alice, "/a", &mine);
        footage.ran(&alice, "asset.set_file", before, wake());
        assert!(said(&mut footage, &mut alice).is_none(), "alone");

        let mut bob = open("bob");
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut both = |alice: &mut Document,
                        bob: &mut Document,
                        done: &dyn Fn(&Document, &Document) -> bool| {
            while !done(alice, bob) {
                assert!(Instant::now() < deadline);
                alice.pump_sync();
                bob.pump_sync();
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        both(&mut alice, &mut bob, &|a, _| {
            a.sharing()
                .is_some_and(crate::document::Sharing::others_here)
        });
        let before = set_file(&mut alice, "/b", &shared);
        footage.ran(&alice, "asset.set_file", before, wake());
        assert!(said(&mut footage, &mut alice).is_none(), "next to it");

        for (item, file, copy) in [("/a", &mine, "a.png"), ("/c", &another, "a_2.png")] {
            let before = set_file(&mut alice, item, &shared);
            let _ = before;
            let before = set_file(&mut alice, item, file);
            footage.ran(&alice, "asset.set_file", before, wake());
            let told = said(&mut footage, &mut alice).expect("told");
            assert_eq!(told.text, tr(ONE));
            let action = told.action.unwrap();
            assert_eq!(action.invocation.id, COPY);
            let items: Vec<PrimPath> =
                serde_json::from_value(action.invocation.params["items"].clone()).unwrap();
            assert_eq!(items, [PrimPath::new(item).unwrap()]);
            footage.copy(&alice, &items, wake());
            let copied = said(&mut footage, &mut alice).expect("copied");
            assert_eq!(copied.text, tr(COPIED).replace("{folder}", FOLDER));
            let copy = root.join("share/Footage").join(copy);
            assert_eq!(original(&alice, item), copy);
            assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(file).unwrap());
        }
        // The other one finds it from the project.
        both(&mut alice, &mut bob, &|_, b| {
            b.stage().has_prim(&PrimPath::new("/c").unwrap())
                && original(b, "/c").ends_with("a_2.png")
        });
        // One step back.
        alice.run(&Invocation::new(bae_ui::action::ids::UNDO));
        assert_eq!(original(&alice, "/c"), another);
        alice.stop_sharing();
        bob.stop_sharing();
    }

    #[test]
    fn the_texts_have_chinese() {
        crate::i18n::register_tables();
        for text in [ONE, SEVERAL, COPY_LABEL, COPYING, COPIED, FAILED] {
            assert!(bae_ui::i18n::has_translation(text), "{text}");
        }
    }
}

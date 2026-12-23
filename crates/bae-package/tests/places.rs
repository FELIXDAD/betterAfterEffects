//! What a saved project says about where its footage is, with the list of this
//! computer's places the app and the MCP server keep
//! (`bae_model::asset::keep_in`; for the whole process, so these tests have
//! one of their own and take turns).

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bae_model::asset::{attrs, keep_in, project_is_at, to_slash};
use bae_model::{AssetFile, AuthorId, CommandRegistry, PrimPath, Project};
use bae_package::{AssetLocation, embed, open_project};
use serde_json::json;

const USER: &str = "xiaoming.zhang";
const FOLDER: &str = "Geheimer Kunde";

struct Desk {
    _turn: MutexGuard<'static, ()>,
    _tmp: tempfile::TempDir,
    root: PathBuf,
    registry: CommandRegistry,
}

impl Desk {
    fn new() -> Self {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let tmp = tempfile::tempdir().unwrap();
        // As projects name files: without Windows' `\\?\`.
        let root = PathBuf::from(to_slash(&tmp.path().canonicalize().unwrap()));
        keep_in(&root.join("state/footage-places"));
        project_is_at(None);
        let mut registry = CommandRegistry::with_builtins();
        bae_package::register_commands(&mut registry);
        Desk {
            _turn: turn,
            _tmp: tmp,
            root,
            registry,
        }
    }

    /// A file of footage, all of its bytes `byte`.
    fn file(&self, name: &str, byte: u8) -> PathBuf {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, [byte; 300]).unwrap();
        path
    }

    /// Imports `file`, or replaces what is at `path` with it.
    fn import(&self, project: &mut Project, path: &str, file: &Path) {
        let at = PrimPath::new(path).unwrap();
        let there = project.stage.has_prim(&at);
        let mut run = |id: &str, params| {
            let who = AuthorId::new("user:test").unwrap();
            self.registry
                .execute(&mut project.stage, &who, id, params)
                .unwrap_or_else(|e| panic!("{id}: {e}"));
        };
        if !there {
            run("prim.create", json!({"path": path, "prim_type": "Asset"}));
        }
        let file = AssetFile::from_path(file, None, false).unwrap();
        run("asset.set_file", json!({"path": at, "file": file}));
    }
}

/// What the project says, as it is stored: `file:relative`, `file:original`.
fn stored(project: &Project, path: &str) -> (Option<String>, String) {
    let prim = project.stage.prim(&PrimPath::new(path).unwrap()).unwrap();
    let text = |attr| prim.value(attr).and_then(|v| v.as_str()).map(str::to_owned);
    (text(attrs::RELATIVE), text(attrs::ORIGINAL).unwrap())
}

fn known(project: &Project, path: &str) -> AssetFile {
    let prim = project.stage.prim(&PrimPath::new(path).unwrap()).unwrap();
    AssetFile::from_prim(&prim).unwrap()
}

/// Everything in the file, every edit in its documents, and the file's bytes.
fn all_text(path: &Path) -> String {
    let raw = fs::read(path).unwrap();
    let mut text = String::new();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&raw)).unwrap();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if entry.name().unwrap().ends_with(".loro") {
            let doc = bae_model::loro::LoroDoc::new();
            doc.import(&content).unwrap();
            let edits = doc.export_json_updates(&Default::default(), &doc.oplog_vv());
            text.push_str(&serde_json::to_string(&edits.unwrap()).unwrap());
        }
        text.push_str(&String::from_utf8_lossy(&content));
    }
    text + &String::from_utf8_lossy(&raw)
}

/// A `.baez` keeps its edit history, for the team; but not one edit in it says
/// which folders this computer has: not the imports before the project was
/// saved first, nor later ones, a replacement, or footage that was deleted.
#[test]
fn a_baez_never_says_where_its_footage_was() {
    let desk = Desk::new();
    let home = format!("Users/{USER}/{FOLDER}");
    let plate = desk.file(&format!("{home}/plate.mov"), 1);
    let second = desk.file(&format!("{home}/second.mov"), 2);
    let gone = desk.file(&format!("{home}/gone.mov"), 3);
    fs::create_dir_all(desk.root.join("work")).unwrap();
    let path = desk.root.join("work/Film.baez");

    let mut project = Project::new();
    desk.import(&mut project, "/plate", &plate);
    desk.import(&mut project, "/gone", &gone);
    fs::remove_file(&gone).unwrap();
    let left_out = embed::save_as(&mut project, &path).unwrap();
    // The user is told where it was; the file does not say.
    let place = to_slash(&desk.root.join(&home).join("gone.mov"));
    assert_eq!(left_out.missing, [("gone.mov".to_owned(), place)]);
    desk.import(&mut project, "/second", &plate);
    desk.import(&mut project, "/second", &second);
    embed::save(&mut project).unwrap();
    let text = all_text(&path);
    for secret in [USER, FOLDER] {
        assert!(!text.contains(secret), "{secret} is in the file");
    }
    assert!(text.contains("second.mov"));

    // Here the originals are used, and known.
    assert_eq!(known(&project, "/second").original, to_slash(&second));
    let find = |asset: &str| {
        let opened = open_project(&path).unwrap();
        opened.locate(&PrimPath::new(asset).unwrap())
    };
    assert_eq!(find("/second").path(), Some(&*second));
    // Rendered again by somebody else: the project shows what is in it.
    fs::write(&second, [9; 200]).unwrap();
    assert!(matches!(find("/second"), AssetLocation::Packaged { .. }));

    // Another computer.
    keep_in(&desk.root.join("elsewhere/footage-places"));
    let mut theirs = Project::open(&path).unwrap();
    let original = known(&theirs, "/plate").original;
    assert!(original.starts_with("local:") && original.ends_with("/plate.mov"));
    assert!(matches!(find("/plate"), AssetLocation::Packaged { .. }));
    let more = desk.file("more/title.png", 4);
    desk.import(&mut theirs, "/title", &more);
    embed::save(&mut theirs).unwrap();

    // Back here, what this computer knew is still in the project.
    keep_in(&desk.root.join("state/footage-places"));
    let again = Project::open(&path).unwrap();
    assert_eq!(known(&again, "/plate").original, to_slash(&plate));
    assert!(matches!(find("/title"), AssetLocation::Packaged { .. }));
}

/// A `.bae` says where its footage is from itself; the whole path too of one
/// that is far away. Saved to another folder it says it from there, for
/// everybody else too.
#[test]
fn a_bae_says_where_its_footage_is_from_itself() {
    let desk = Desk::new();
    let near = desk.file("job/footage/near.mov", 1);
    let far = desk.file("far.mov", 2);
    let deep = desk.root.join("job/a/b/c/d/e/f");
    fs::create_dir_all(&deep).unwrap();
    let path = desk.root.join("job/Film.bae");

    let mut project = Project::new();
    desk.import(&mut project, "/near", &near);
    let (relative, original) = stored(&project, "/near");
    assert!(relative.is_none() && original.starts_with("local:"));
    embed::save_as(&mut project, &path).unwrap();
    let (relative, original) = stored(&project, "/near");
    assert_eq!(relative.as_deref(), Some("../footage/near.mov"));
    assert!(original.starts_with("local:"), "{original}");
    // A save that fails changes nothing.
    let nowhere = desk.root.join("no/such/folder/Film.bae");
    embed::save_as(&mut project, &nowhere).unwrap_err();
    let (relative, _) = stored(&project, "/near");
    assert_eq!(relative.as_deref(), Some("../footage/near.mov"));
    // Imported while it is open.
    desk.import(&mut project, "/far", &far);
    assert_eq!(stored(&project, "/far").0.as_deref(), Some("../../far.mov"));

    // Seven folders further down: the whole path, and the way there for a
    // computer that has the disk under another name.
    let moved = deep.join("Film.bae");
    embed::save_as(&mut project, &moved).unwrap();
    let up = "../".repeat(7);
    for (asset, file, relative) in [
        ("/near", &near, format!("{up}footage/near.mov")),
        ("/far", &far, format!("{up}../far.mov")),
    ] {
        let want = (Some(relative), to_slash(file));
        assert_eq!(stored(&project, asset), want, "{asset}");
    }
    let other = desk.root.with_extension("mounted elsewhere");
    fs::rename(&desk.root, &other).unwrap();
    let opened = open_project(other.join("job/a/b/c/d/e/f/Film.bae")).unwrap();
    assert_eq!(opened.missing(), []);
    fs::rename(&other, &desk.root).unwrap();
    embed::save_as(&mut project, &desk.root.join("job/a/Film.bae")).unwrap();
    let (relative, _) = stored(&project, "/near");
    assert_eq!(relative.as_deref(), Some("../../footage/near.mov"));

    // On another computer the relative path is all there is.
    keep_in(&desk.root.join("elsewhere/footage-places"));
    let opened = open_project(desk.root.join("job/a/Film.bae")).unwrap();
    assert_eq!(opened.missing(), []);
}

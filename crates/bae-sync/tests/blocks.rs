//! Pixels painted by several people in a project that is one file (`docs/spec/blocks.md`): they
//! come through the team folder beside the edits, and whoever closes the project last takes them
//! into its file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_blocks::{Blocks, Record, needed};
use bae_model::project::{WriteJob, team_folder};
use bae_model::tiles::Content;
use bae_model::{
    AuthorId, ModelError, Op, PrimPath, PrimType, Project, ProjectError, TileFormat, Tiles, Value,
};
use bae_sync::{
    Backoff, ClientId, Connection, ConnectionConfig, DirConfig, Folded, Target, discard, fold,
};

const FORMAT: TileFormat = TileFormat {
    side: 32,
    channels: 4,
    bytes: 1,
};

fn layer() -> PrimPath {
    PrimPath::new("/photo/layer").unwrap()
}

fn record(n: u32) -> Record {
    let pixels = (0..32 * 32).flat_map(|i: u32| (n ^ (i / 64)).to_le_bytes());
    Record::new(FORMAT, pixels.collect()).unwrap()
}

struct App {
    id: String,
    path: PathBuf,
    project: Project,
    conn: Option<Connection>,
    blocks: Blocks,
}

impl App {
    fn open(dir: &Path, id: &str) -> App {
        let path = dir.join("Film.bae");
        let mut config = ConnectionConfig::new(ClientId::new(id).unwrap(), Arc::new(|| {}));
        config.folder = DirConfig {
            poll_interval: Duration::from_millis(20),
            watch: false,
            rejoin: true,
            ..DirConfig::default()
        };
        config.backoff = Backoff {
            first: Duration::from_millis(50),
            max: Duration::from_millis(200),
            jitter: 0.0,
            ..Backoff::default()
        };
        // A computer of their own.
        let blocks = Blocks::new(&dir.join(id), Some(&path));
        let project = Project::open(&path).unwrap();
        blocks.share(Some((&team_folder(&path), id)));
        blocks.send(needed(&project.stage));
        App {
            id: id.to_owned(),
            conn: Some(Connection::start(Target::Folder(path.clone()), config)),
            path,
            project,
            blocks,
        }
    }

    fn pump(&mut self) {
        let conn = self.conn.as_mut().expect("open");
        let out = conn.pump(&mut self.project.stage);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
    }

    fn tiles(&self) -> Tiles {
        match self.project.stage.prim(&layer()).unwrap().value("pixels") {
            Some(Value::Tiles(t)) => (**t).clone(),
            _ => Tiles::new(FORMAT),
        }
    }

    /// `late`: they hear of it before its pixels are there.
    fn paint(&mut self, at: [i32; 2], n: u32, late: bool) {
        let mut tiles = self.tiles();
        let name = match late {
            true => record(n).name(),
            false => self.blocks.put(record(n)),
        };
        tiles.put([(at, Content::Block(name))]);
        let who = AuthorId::new(&format!("user:{}", self.id)).unwrap();
        let set = Op::SetValue {
            path: layer(),
            attr: "pixels".into(),
            value: Some(Value::Tiles(Arc::new(tiles))),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        self.project
            .stage
            .transact::<_, ModelError>(&who, "paint", edit)
            .unwrap();
        self.blocks.flush();
    }

    fn save(&mut self) {
        let mut names = Vec::new();
        let contents = self.project.contents().edited(|stage| {
            names = needed(stage);
            Ok::<_, ProjectError>(())
        });
        let save = self.blocks.for_save(names, false).unwrap();
        let contents = contents.unwrap().also(save.embed, save.forget);
        let saved = contents.write(&self.path, WriteJob::default()).unwrap();
        self.project.saved_while_linked(&saved);
        self.blocks.saved(Some(&self.path));
    }

    fn end(&mut self) -> bool {
        self.blocks.close(false);
        let conn = self.conn.take().expect("open");
        let mut closing = conn.close(&mut self.project.stage);
        closing
            .wait(Duration::from_secs(10))
            .expect("closed")
            .is_ok()
    }

    fn close(mut self) -> Folded {
        assert!(self.end());
        fold(&self.path).unwrap()
    }

    /// Without saving.
    fn give_up(mut self) -> Folded {
        self.end();
        let id = ClientId::new(&self.id).unwrap();
        discard(&self.path, &id, WriteJob::default()).unwrap()
    }
}

fn start() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::new();
    let create = |path: PrimPath, prim_type| Op::CreatePrim {
        path,
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let make = |tx: &mut bae_model::Transaction<'_>| {
        tx.apply(create(layer().parent().unwrap(), PrimType::PHOTO))?;
        tx.apply(create(layer(), PrimType::PHOTO_LAYER)).map(|_| ())
    };
    project
        .stage
        .transact::<_, ModelError>(&AuthorId::system(), "make", make)
        .unwrap();
    project.save_as(dir.path().join("Film.bae")).unwrap();
    dir
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// What is in the first row of the file, as somebody sees it who was never there: `-` for what is
/// not there.
fn in_file(dir: &Path) -> String {
    let path = dir.join("Film.bae");
    let project = Project::open(&path).unwrap();
    let blocks = Blocks::new(&dir.join("nobody"), Some(&path));
    let Some(Value::Tiles(tiles)) = project
        .stage
        .prim(&layer())
        .unwrap()
        .value("pixels")
        .cloned()
    else {
        return String::new();
    };
    let one = |x: i32| {
        let [tile] = tiles.at([x, 0]) else {
            return ".".to_owned();
        };
        let Content::Block(name) = tile.content else {
            return ".".to_owned();
        };
        let read = blocks.read(name).ok();
        read.map_or("-".to_owned(), |r| r.pixels[0].to_string())
    };
    (0..4).map(one).collect::<Vec<_>>().join(" ")
}

fn only_the_file(dir: &Path) -> bool {
    !team_folder(&dir.join("Film.bae")).exists()
}

#[test]
fn the_last_one_takes_the_pixels_of_all_into_the_file() {
    let dir = start();
    let mut alice = App::open(dir.path(), "alice");
    let mut bob = App::open(dir.path(), "bob");
    alice.paint([0, 0], 1, false);
    bob.paint([1, 0], 2, false);
    wait("both", || {
        alice.pump();
        bob.pump();
        alice.tiles().len() == 2 && bob.tiles().len() == 2
    });
    // Each sees what the other painted.
    for name in needed(&alice.project.stage) {
        alice.blocks.read(name).unwrap();
        bob.blocks.read(name).unwrap();
    }
    assert_eq!(alice.close(), Folded::Open);
    assert_eq!(bob.close(), Folded::Done { written: true });
    assert_eq!(in_file(dir.path()), "1 2 . .");
    assert!(only_the_file(dir.path()));
}

/// Somebody was here and has left; what is given up then is not saved because of them.
#[test]
fn what_is_given_up_stays_out_of_the_file() {
    let dir = start();
    let mut alice = App::open(dir.path(), "alice");
    let mut bob = App::open(dir.path(), "bob");
    bob.paint([1, 0], 2, false);
    wait("Bob's", || {
        alice.pump();
        bob.pump();
        alice.tiles().len() == 1
    });
    alice.save();
    assert_eq!(bob.close(), Folded::Open);
    alice.paint([0, 0], 1, false);
    alice.pump();
    assert_eq!(alice.give_up(), Folded::Done { written: false });
    assert_eq!(in_file(dir.path()), ". 2 . .");
    assert!(only_the_file(dir.path()));
}

/// Saved by one before the pixels of the other had come: they are taken into the file when it is
/// closed, also by somebody who gives up what they did since.
#[test]
fn pixels_that_come_after_the_edit_was_saved_get_into_the_file() {
    for give_up in [false, true] {
        let dir = start();
        let mut alice = App::open(dir.path(), "alice");
        let mut bob = App::open(dir.path(), "bob");
        bob.paint([1, 0], 2, true);
        wait("Bob's edit", || {
            alice.pump();
            bob.pump();
            alice.tiles().len() == 1
        });
        alice.save();
        assert_eq!(in_file(dir.path()), ". - . .");
        bob.blocks.put(record(2));
        assert_eq!(bob.close(), Folded::Open);
        if give_up {
            alice.paint([0, 0], 1, false);
            alice.pump();
            assert_eq!(alice.give_up(), Folded::Done { written: false });
        } else {
            alice.pump();
            alice.close();
        }
        assert_eq!(in_file(dir.path()), ". 2 . .");
        assert!(only_the_file(dir.path()), "{give_up}");
    }
}
